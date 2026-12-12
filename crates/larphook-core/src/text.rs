//! Guards for text that a stranger may have written.
//!
//! A hostile `mod.toml`, `signature.toml` or `compatibility.toml` can be very
//! large, can hold a NUL byte, or can nest brackets until the TOML parser runs
//! out of stack. Every loader calls these checks before it parses a file, so
//! the refusal names the file and the limit and nothing is parsed first.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use crate::error::{ErrorCode, LarpError, LarpResult};

/// Deepest bracket nesting any text file may use.
pub const MAX_NESTING: usize = 32;

/// Refuse text that is too large, holds a NUL byte or nests too deeply.
///
/// The message is one sentence that names the file and the limit.
pub fn guard(what: &str, text: &str, max_bytes: usize) -> LarpResult<()> {
    if text.len() > max_bytes {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("{what} is {} bytes, the limit is {max_bytes}", text.len()),
        ));
    }
    if text.contains('\0') {
        return Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("{what} contains a NUL byte"),
        ));
    }
    let depth = nesting_depth(text);
    if depth > MAX_NESTING {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("{what} nests brackets {depth} deep, the limit is {MAX_NESTING}"),
        ));
    }
    Ok(())
}

/// Read a text file with a hard size limit.
///
/// The size is checked from the file metadata first, then again on the bytes
/// that were read, so a file that grows while it is read is still refused.
pub fn read(path: &Path, what: &str, max_bytes: u64) -> LarpResult<String> {
    let metadata = fs::metadata(path).map_err(LarpError::io(format!(
        "could not read {what} {}",
        path.display()
    )))?;
    if metadata.len() > max_bytes {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!(
                "{what} {} is {} bytes, the limit is {max_bytes}",
                path.display(),
                metadata.len()
            ),
        ));
    }
    let mut text = String::new();
    File::open(path)
        .map_err(LarpError::io(format!(
            "could not read {what} {}",
            path.display()
        )))?
        .take(max_bytes + 1)
        .read_to_string(&mut text)
        .map_err(LarpError::io(format!(
            "could not read {what} {}",
            path.display()
        )))?;
    if text.len() as u64 > max_bytes {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("{what} {} is larger than {max_bytes} bytes", path.display()),
        ));
    }
    Ok(text)
}

/// Deepest nesting of `[`, `{` and `(`.
///
/// Brackets inside strings and comments do not count, so a description that
/// contains `[` cannot make a valid manifest look hostile. The scan is
/// deliberately simple: it stops at the limit as soon as the depth is over it.
fn nesting_depth(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut depth = 0usize;
    let mut deepest = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'#' => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'"' | b'\'' => {
                let quote = bytes[index];
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' && quote == b'"' {
                        index += 2;
                        continue;
                    }
                    if bytes[index] == quote {
                        index += 1;
                        break;
                    }
                    index += 1;
                }
            }
            b'[' | b'{' | b'(' => {
                depth += 1;
                deepest = deepest.max(depth);
                index += 1;
            }
            b']' | b'}' | b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            _ => index += 1,
        }
        if deepest > MAX_NESTING {
            return deepest;
        }
    }
    deepest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_file_passes() {
        guard(
            "mod.toml",
            "schema_version = 1\n[mod]\nname = \"[x]\"\n",
            128,
        )
        .unwrap();
    }

    #[test]
    fn a_large_file_is_refused_with_the_size() {
        let error = guard("mod.toml", &"x".repeat(65), 64).unwrap_err();
        assert_eq!(error.code, ErrorCode::LimitExceeded);
        assert!(error.message.contains("65 bytes"), "{error}");
        assert!(error.message.contains("limit is 64"), "{error}");
    }

    #[test]
    fn a_nul_byte_is_refused() {
        let error = guard("mod.toml", "a\0b", 64).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
        assert!(error.message.contains("NUL"), "{error}");
    }

    #[test]
    fn deep_nesting_is_refused() {
        let text = format!("a = {}{}", "[".repeat(40), "]".repeat(40));
        let error = guard("mod.toml", &text, 4096).unwrap_err();
        assert_eq!(error.code, ErrorCode::LimitExceeded);
        assert!(error.message.contains("nests brackets"), "{error}");
    }

    #[test]
    fn brackets_inside_strings_and_comments_do_not_count() {
        let mut text = String::new();
        text.push_str("description = \"");
        text.push_str(&"[".repeat(200));
        text.push_str("\"\n# ");
        text.push_str(&"{".repeat(200));
        text.push('\n');
        guard("mod.toml", &text, 4096).unwrap();
    }

    #[test]
    fn read_checks_the_size_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mod.toml");
        std::fs::write(&path, "x".repeat(100)).unwrap();
        let error = read(&path, "mod.toml", 64).unwrap_err();
        assert_eq!(error.code, ErrorCode::LimitExceeded);
        assert_eq!(read(&path, "mod.toml", 100).unwrap().len(), 100);
    }
}
