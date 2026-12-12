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

use std::collections::{BTreeMap, HashSet};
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
use larphook_core::paths::safe_join;
use larphook_core::text;

/// The signature block inside a package, at the archive root.
pub const SIGNATURE_FILE: &str = "signature.toml";
/// The user's trust store, beside `config.toml`.
pub const TRUST_STORE_FILE: &str = "trusted-keys.toml";
pub const SIGNATURE_SCHEMA_VERSION: u32 = 1;
pub const ALGORITHM: &str = "ed25519";
const KEY_FILE_SCHEMA_VERSION: u32 = 1;
const PAYLOAD_HEADER: &[u8] = b"larphook-package-files-v1\n";
/// Largest `signature.toml`, in bytes.
pub const MAX_SIGNATURE_BYTES: usize = 1024 * 1024;
/// Most files one signature may cover. It matches the archive file limit.
pub const MAX_SIGNED_FILES: usize = 4096;
/// Longest path a signature or trust store may name, in bytes.
pub const MAX_PATH_BYTES: usize = 512;
/// Largest trust store, in bytes.
pub const MAX_TRUST_STORE_BYTES: usize = 1024 * 1024;
/// Most keys one trust store may hold.
pub const MAX_TRUSTED_KEYS: usize = 256;
/// Longest key label, in bytes.
pub const MAX_LABEL_BYTES: usize = 120;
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

    pub fn parse(source: &str) -> LarpResult<Self> {
        text::guard(SIGNATURE_FILE, source, MAX_SIGNATURE_BYTES)?;
        let block: Self = toml::from_str(source).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("signature.toml: {error}"),
            )
        })?;
        block.validate()?;
        Ok(block)
    }

    pub fn load(path: &Path) -> LarpResult<Self> {
        let source =
            text::read(path, SIGNATURE_FILE, MAX_SIGNATURE_BYTES as u64).map_err(|error| {
                LarpError::new(error.code, format!("{}: {}", path.display(), error.message))
            })?;
        Self::parse(&source)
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
        if self.key_id.is_empty() || self.key_id.len() > 32 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                "signature.toml key_id must be 1 to 32 hex characters".to_owned(),
            ));
        }
        from_hex(&self.public_key, 32, "public key")?;
        from_hex(&self.signature, 64, "signature")?;
        if self.files.len() > MAX_SIGNED_FILES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "signature.toml covers {} files, the limit is {MAX_SIGNED_FILES}",
                    self.files.len()
                ),
            ));
        }
        let mut seen = HashSet::new();
        for file in &self.files {
            check_signed_path(&file.path)?;
            if !is_sha256(&file.sha256) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("signature.toml has an invalid SHA-256 for {}", file.path),
                ));
            }
            if !seen.insert(file.path.as_str()) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("signature.toml lists {} more than once", file.path),
                ));
            }
        }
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
        // A map keeps the check linear. A hostile package with thousands of
        // entries must not turn verification into a quadratic loop.
        let mut present: BTreeMap<&str, &str> = BTreeMap::new();
        for file in files {
            if present
                .insert(file.path.as_str(), file.sha256.as_str())
                .is_some()
            {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("file {} appears more than once", file.path),
                ));
            }
        }
        let signed: BTreeMap<&str, &str> = self
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.sha256.as_str()))
            .collect();
        for path in present.keys() {
            if !signed.contains_key(path) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("file {path} is not covered by the signature"),
                ));
            }
        }
        for file in &self.files {
            match present.get(file.path.as_str()) {
                Some(found) if *found != file.sha256 => {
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

    pub fn from_secret_file(source: &str) -> LarpResult<Self> {
        text::guard("signing key", source, 8 * 1024)
            .map_err(|error| LarpError::new(ErrorCode::InvalidArgument, error.message))?;
        let file: SecretKeyFile = toml::from_str(source).map_err(|error| {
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

    pub fn from_public_file(source: &str) -> LarpResult<Self> {
        text::guard("public key", source, 8 * 1024)
            .map_err(|error| LarpError::new(ErrorCode::InvalidArgument, error.message))?;
        let file: PublicKeyFile = toml::from_str(source).map_err(|error| {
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
        Self::load_file_with_label(path).map(|(key, _)| key)
    }

    /// Read a public key file and the label it carries, if any.
    pub fn load_file_with_label(path: &Path) -> LarpResult<(Self, String)> {
        let text = fs::read_to_string(path).map_err(LarpError::io(format!(
            "could not read the public key {}",
            path.display()
        )))?;
        let key = Self::from_public_file(&text)?;
        let label = toml::from_str::<PublicKeyFile>(&text)
            .map(|file| file.label)
            .unwrap_or_default();
        Ok((key, label))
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

// ---- Trust store ------------------------------------------------------------

/// Public keys the user trusts, stored as `trusted-keys.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrustStore {
    pub schema_version: u32,
    pub keys: Vec<TrustedKey>,
}

impl Default for TrustStore {
    fn default() -> Self {
        Self {
            schema_version: 1,
            keys: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedKey {
    pub key_id: String,
    pub public_key: String,
    #[serde(default)]
    pub label: String,
    /// The day the key was added, as `YYYY-MM-DD`. Empty in an older store.
    #[serde(default)]
    pub added: String,
}

impl TrustStore {
    pub fn parse(source: &str) -> LarpResult<Self> {
        text::guard(TRUST_STORE_FILE, source, MAX_TRUST_STORE_BYTES)?;
        let store: Self = toml::from_str(source).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("{TRUST_STORE_FILE}: {error}"),
            )
        })?;
        store.validate()?;
        Ok(store)
    }

    fn validate(&self) -> LarpResult<()> {
        if self.schema_version != 1 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("{TRUST_STORE_FILE} schema {} is not 1", self.schema_version),
            ));
        }
        if self.keys.len() > MAX_TRUSTED_KEYS {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{TRUST_STORE_FILE} holds {} keys, the limit is {MAX_TRUSTED_KEYS}",
                    self.keys.len()
                ),
            ));
        }
        let mut seen = HashSet::new();
        for key in &self.keys {
            if key.key_id.is_empty() || key.key_id.len() > 32 {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{TRUST_STORE_FILE} has a key_id that is not 1 to 32 hex characters"),
                ));
            }
            if key.label.len() > MAX_LABEL_BYTES {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!("{TRUST_STORE_FILE} has a label longer than {MAX_LABEL_BYTES} bytes"),
                ));
            }
            from_hex(&key.public_key, 32, "trusted public key").map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{TRUST_STORE_FILE}: {}", error.message),
                )
            })?;
            if !seen.insert(key.key_id.as_str()) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{TRUST_STORE_FILE} lists key {} more than once", key.key_id),
                ));
            }
        }
        Ok(())
    }

    /// Load the store. A missing file is an empty store; a broken file is
    /// reported and treated as empty, so a bad edit cannot stop startup.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        if fs::metadata(path).is_err() {
            return (Self::default(), None);
        }
        match text::read(path, TRUST_STORE_FILE, MAX_TRUST_STORE_BYTES as u64) {
            Ok(source) => match Self::parse(&source) {
                Ok(store) => (store, None),
                Err(error) => (
                    Self::default(),
                    Some(format!("{}: using an empty trust store", error.message)),
                ),
            },
            Err(error) => (
                Self::default(),
                Some(format!("{}: using an empty trust store", error.message)),
            ),
        }
    }

    pub fn to_toml(&self) -> LarpResult<String> {
        toml::to_string(self)
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))
    }

    /// Write the store. The text goes to a temporary file next to it and is
    /// then moved into place, so a crash cannot leave half a store behind.
    pub fn save(&self, path: &Path) -> LarpResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(LarpError::io(format!(
                "could not create {}",
                parent.display()
            )))?;
        }
        let text = self.to_toml()?;
        let temp = path.with_file_name(format!("{TRUST_STORE_FILE}.new-{}", std::process::id()));
        fs::write(&temp, text)
            .map_err(LarpError::io(format!("could not write {}", temp.display())))?;
        fs::rename(&temp, path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            LarpError::io(format!("could not replace {}", path.display()))(error)
        })
    }

    /// True when both the id and the key bytes match a trusted entry. The
    /// bytes are compared so a key id cannot be spoofed.
    pub fn contains(&self, key_id: &str, public_key_hex: &str) -> bool {
        self.keys
            .iter()
            .any(|key| key.key_id == key_id && key.public_key.eq_ignore_ascii_case(public_key_hex))
    }

    /// True when this public key is trusted.
    pub fn trusts(&self, key: &VerifyingKey) -> bool {
        self.contains(key.key_id(), &key.public_key_hex())
    }

    /// Add a key, remembering the day it was added. Returns false when it was
    /// already there.
    pub fn add(&mut self, key: &VerifyingKey, label: &str, added: &str) -> bool {
        if self.trusts(key) {
            return false;
        }
        self.keys.push(TrustedKey {
            key_id: key.key_id().to_owned(),
            public_key: key.public_key_hex(),
            label: label.to_owned(),
            added: added.to_owned(),
        });
        self.keys
            .sort_by(|left, right| left.key_id.cmp(&right.key_id));
        true
    }

    pub fn remove(&mut self, key_id: &str) -> bool {
        let before = self.keys.len();
        self.keys.retain(|key| key.key_id != key_id);
        self.keys.len() != before
    }
}

// ---- Hashing a package ------------------------------------------------------

/// Hash every file in an installed package folder.
pub fn folder_files(root: &Path) -> LarpResult<Vec<FileHash>> {
    let mut files = Vec::new();
    collect_folder(root, root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_folder(root: &Path, current: &Path, files: &mut Vec<FileHash>) -> LarpResult<()> {
    let entries = fs::read_dir(current).map_err(LarpError::io(format!(
        "could not read {}",
        current.display()
    )))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect_folder(root, &path, files)?;
            continue;
        }
        // A symbolic link never ships: extraction refuses one, so it is not
        // part of the package.
        if !kind.is_file() {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let name = relative.to_string_lossy().replace('\\', "/");
        if is_unsigned(&name) {
            continue;
        }
        files.push(FileHash {
            sha256: sha256_file(&path)?,
            path: name,
        });
    }
    Ok(())
}

/// Hash every file in a `.larpmod` archive.
pub fn archive_files(archive_path: &Path) -> LarpResult<Vec<FileHash>> {
    let file = File::open(archive_path).map_err(LarpError::io(format!(
        "could not open {}",
        archive_path.display()
    )))?;
    let mut archive = ZipArchive::new(file).map_err(|error| {
        LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("not a ZIP archive: {error}"),
        )
    })?;
    if archive.len() > MAX_SIGNED_FILES {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!(
                "archive has {} entries, the limit is {MAX_SIGNED_FILES}",
                archive.len()
            ),
        ));
    }
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| LarpError::new(ErrorCode::ManifestInvalid, error.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_owned();
        check_signed_path(&name)?;
        if is_unsigned(&name) {
            continue;
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "archive has more than one entry named {name} (names are compared without case)"
                ),
            ));
        }
        let sha256 = sha256_reader(&mut entry)?;
        files.push(FileHash { path: name, sha256 });
    }
    files.sort();
    Ok(files)
}

fn is_unsigned(path: &str) -> bool {
    UNSIGNED_FILES.contains(&path)
}

/// A signature may only name a path inside the package, and only a short one.
fn check_signed_path(path: &str) -> LarpResult<()> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("signature path must be 1 to {MAX_PATH_BYTES} bytes, got {path:?}"),
        ));
    }
    safe_join(Path::new("."), path).map_err(|error| {
        LarpError::new(
            ErrorCode::ManifestInvalid,
            format!(
                "signature path {path} is not inside the package: {}",
                error.message
            ),
        )
    })?;
    Ok(())
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

// ---- Verify and sign --------------------------------------------------------

/// What a package's signature says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureState {
    /// There is no `signature.toml`.
    Missing,
    /// The signature verifies and the key is in the trust store.
    Trusted { key_id: String },
    /// The signature verifies but the user does not trust the key.
    Untrusted { key_id: String },
    /// The signature cannot be read or does not match the files.
    Invalid {
        key_id: Option<String>,
        reason: String,
    },
}

impl SignatureState {
    pub fn is_trusted(&self) -> bool {
        matches!(self, Self::Trusted { .. })
    }

    pub fn key_id(&self) -> Option<&str> {
        match self {
            Self::Trusted { key_id } | Self::Untrusted { key_id } => Some(key_id),
            Self::Invalid { key_id, .. } => key_id.as_deref(),
            Self::Missing => None,
        }
    }

    /// A short sentence for logs and CLI output.
    pub fn describe(&self) -> String {
        match self {
            Self::Missing => "the package is not signed".to_owned(),
            Self::Trusted { key_id } => format!("signed by trusted key {key_id}"),
            Self::Untrusted { key_id } => {
                format!("signed by key {key_id}, which is not in the trust store")
            }
            Self::Invalid { reason, .. } => format!("the signature does not match: {reason}"),
        }
    }
}

/// Verify an installed package folder against the trust store.
pub fn verify_folder(root: &Path, trust: &TrustStore) -> SignatureState {
    let path = root.join(SIGNATURE_FILE);
    if !path.is_file() {
        return SignatureState::Missing;
    }
    judge(SignatureBlock::load(&path), folder_files(root), trust)
}

/// Verify a `.larpmod` archive against the trust store.
pub fn verify_archive(archive_path: &Path, trust: &TrustStore) -> SignatureState {
    let block = match archive_signature(archive_path) {
        None => return SignatureState::Missing,
        Some(result) => result,
    };
    judge(block, archive_files(archive_path), trust)
}

/// Verify a folder or an archive, whichever the path is.
pub fn verify_path(path: &Path, trust: &TrustStore) -> SignatureState {
    if path.is_dir() {
        verify_folder(path, trust)
    } else {
        verify_archive(path, trust)
    }
}

/// Read `signature.toml` from an archive. `None` means it has none.
fn archive_signature(archive_path: &Path) -> Option<LarpResult<SignatureBlock>> {
    let file = File::open(archive_path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let entry = archive.by_name(SIGNATURE_FILE).ok()?;
    if entry.size() > MAX_SIGNATURE_BYTES as u64 {
        return Some(Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!(
                "signature.toml is {} bytes, the limit is {MAX_SIGNATURE_BYTES}",
                entry.size()
            ),
        )));
    }
    let mut text = String::new();
    use std::io::Read;
    if entry
        .take(MAX_SIGNATURE_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .is_err()
    {
        return Some(Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            "signature.toml is not text",
        )));
    }
    if text.len() > MAX_SIGNATURE_BYTES {
        return Some(Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("signature.toml is larger than {MAX_SIGNATURE_BYTES} bytes"),
        )));
    }
    Some(SignatureBlock::parse(&text))
}

fn judge(
    block: LarpResult<SignatureBlock>,
    files: LarpResult<Vec<FileHash>>,
    trust: &TrustStore,
) -> SignatureState {
    let block = match block {
        Ok(block) => block,
        Err(error) => {
            return SignatureState::Invalid {
                key_id: None,
                reason: error.message,
            };
        }
    };
    let key_id = Some(block.key_id.clone());
    let files = match files {
        Ok(files) => files,
        Err(error) => {
            return SignatureState::Invalid {
                key_id,
                reason: error.message,
            };
        }
    };
    if let Err(error) = block.verify(&files) {
        return SignatureState::Invalid {
            key_id,
            reason: error.message,
        };
    }
    if trust.contains(&block.key_id, &block.public_key) {
        SignatureState::Trusted {
            key_id: block.key_id,
        }
    } else {
        SignatureState::Untrusted {
            key_id: block.key_id,
        }
    }
}

/// Sign a package folder in place: write `signature.toml` beside its files.
pub fn sign_folder(root: &Path, key: &SigningKey) -> LarpResult<SignatureBlock> {
    let files = folder_files(root)?;
    let block = SignatureBlock::create(key, &files);
    block.save(&root.join(SIGNATURE_FILE))?;
    Ok(block)
}

/// Sign a `.larpmod` archive in place: rebuild it with `signature.toml` added.
pub fn sign_archive(archive_path: &Path, key: &SigningKey) -> LarpResult<SignatureBlock> {
    let files = archive_files(archive_path)?;
    let block = SignatureBlock::create(key, &files);
    rewrite_archive(archive_path, &block)?;
    Ok(block)
}

fn rewrite_archive(archive_path: &Path, block: &SignatureBlock) -> LarpResult<()> {
    let file = File::open(archive_path).map_err(LarpError::io(format!(
        "could not open {}",
        archive_path.display()
    )))?;
    let mut archive = ZipArchive::new(file).map_err(|error| {
        LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("not a ZIP archive: {error}"),
        )
    })?;
    let temp = archive_path.with_extension("larpmod.tmp");
    let write = (|| -> LarpResult<()> {
        let output = File::create(&temp).map_err(LarpError::io(format!(
            "could not create {}",
            temp.display()
        )))?;
        let mut zip = zip::ZipWriter::new(output);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| LarpError::new(ErrorCode::ManifestInvalid, error.to_string()))?;
            let name = entry.name().to_owned();
            if entry.is_dir() || name == SIGNATURE_FILE {
                continue;
            }
            let mut content = Vec::new();
            use std::io::Read;
            entry
                .read_to_end(&mut content)
                .map_err(LarpError::io(format!("could not read {name}")))?;
            zip.start_file(&name, options)
                .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
            zip.write_all(&content)?;
        }
        zip.start_file(SIGNATURE_FILE, options)
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
        zip.write_all(block.to_toml()?.as_bytes())?;
        zip.finish()
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
        Ok(())
    })();
    if let Err(error) = write {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    fs::rename(&temp, archive_path).map_err(|error| {
        let _ = fs::remove_file(&temp);
        LarpError::io(format!("could not replace {}", archive_path.display()))(error)
    })
}

// ---- Policy -----------------------------------------------------------------

/// The result of a signature policy check, ready for the runtime to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureDecision {
    /// Nothing to say: a trusted signature, or checking is off.
    Allow,
    /// Load the package, but write this line to the log.
    Warn(String),
    /// Do not load the package.
    Refuse(LarpError),
}

/// Apply `compatibility.toml`'s signature policy to a verification result.
pub fn apply_policy(
    policy: SignaturePolicy,
    id: &str,
    state: &SignatureState,
) -> SignatureDecision {
    if state.is_trusted() {
        return SignatureDecision::Allow;
    }
    let reason = state.describe();
    match policy {
        SignaturePolicy::Off => SignatureDecision::Allow,
        SignaturePolicy::Warn => SignatureDecision::Warn(format!(
            "{id}: {reason}; signature = \"warn\" loads the package anyway"
        )),
        SignaturePolicy::Require => {
            let hint = match state {
                SignatureState::Untrusted { .. } | SignatureState::Invalid { .. } => {
                    "; add the author's public key with `larphook-cli mods trust <public-key-file>`"
                }
                _ => "",
            };
            SignatureDecision::Refuse(LarpError::new(
                ErrorCode::PermissionDenied,
                format!("{id}: {reason}; compatibility.toml sets signature = \"require\"{hint}"),
            ))
        }
    }
}

// ---- Hex helpers ------------------------------------------------------------

fn to_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn from_hex(text: &str, expected: usize, what: &str) -> LarpResult<Vec<u8>> {
    let text = text.trim();
    if text.len() != expected * 2 {
        return Err(LarpError::new(
            ErrorCode::InvalidArgument,
            format!(
                "{what} must be {} hex characters, got {}",
                expected * 2,
                text.len()
            ),
        ));
    }
    let mut bytes = Vec::with_capacity(expected);
    let raw = text.as_bytes();
    for pair in raw.chunks(2) {
        let high = hex_digit(pair[0]).ok_or_else(|| invalid_hex(what))?;
        let low = hex_digit(pair[1]).ok_or_else(|| invalid_hex(what))?;
        bytes.push(high << 4 | low);
    }
    Ok(bytes)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn invalid_hex(what: &str) -> LarpError {
    LarpError::new(
        ErrorCode::InvalidArgument,
        format!("{what} is not hexadecimal"),
    )
}
