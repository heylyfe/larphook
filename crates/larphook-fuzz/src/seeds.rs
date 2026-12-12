//! The fixed list of hostile inputs that every run starts from.
//!
//! Each seed is a small file that a stranger could send. The package seeds go
//! through the production installer; the manifest seeds go through the
//! production parser. The lists are also the deterministic test that runs in
//! every `cargo test`, so a normal CI run exercises them without a fuzzing
//! session.

use std::io::Write;

use crate::{Seed, read_manifest, read_package};

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn symlink_zip() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o120777);
    writer.start_file("link.lua", options).unwrap();
    writer.write_all(b"/etc/passwd").unwrap();
    writer.finish().unwrap().into_inner()
}

const MANIFEST: &[u8] = br#"
schema_version = 1
[mod]
id = "seed.test"
name = "Seed"
version = "1.0.0"
type = "lua"
entry = "main.lua"
"#;

/// Every package input the harness starts from.
///
/// The list covers a path that escapes, an absolute path, a drive letter, a
/// backslash path, a symbolic link, an empty file, a file that is not a zip,
/// a cut zip, a nested clash, a reserved Windows name, a name with a trailing
/// dot, a path over 512 bytes, an oversized manifest, a deeply nested
/// manifest, too many entries and one file over the size limit.
pub fn package_seeds() -> Vec<Seed> {
    let mut seeds = vec![
        Seed {
            name: "empty",
            bytes: Vec::new(),
        },
        Seed {
            name: "not-a-zip",
            bytes: b"PK\x03\x04 this is not really a zip".to_vec(),
        },
        Seed {
            name: "traversal",
            bytes: zip(&[("mod.toml", MANIFEST), ("../evil.lua", b"x")]),
        },
        Seed {
            name: "absolute",
            bytes: zip(&[("mod.toml", MANIFEST), ("/etc/passwd", b"x")]),
        },
        Seed {
            name: "drive-letter",
            bytes: zip(&[("mod.toml", MANIFEST), ("C:\\evil.dll", b"x")]),
        },
        Seed {
            name: "backslash",
            bytes: zip(&[("mod.toml", MANIFEST), ("a\\..\\b.lua", b"x")]),
        },
        Seed {
            name: "symlink",
            bytes: symlink_zip(),
        },
        Seed {
            name: "reserved-name",
            bytes: zip(&[("mod.toml", MANIFEST), ("CON", b"x")]),
        },
        Seed {
            name: "trailing-dot",
            bytes: zip(&[("mod.toml", MANIFEST), ("bad.", b"x")]),
        },
        Seed {
            name: "nested-clash",
            bytes: zip(&[("mod.toml", MANIFEST), ("a", b"x"), ("a/b.lua", b"y")]),
        },
        Seed {
            name: "deep-manifest",
            bytes: zip(&[(
                "mod.toml",
                format!(
                    "schema_version = 1\ndeep = {}{}",
                    "[".repeat(64),
                    "]".repeat(64)
                )
                .as_bytes(),
            )]),
        },
        Seed {
            name: "huge-manifest",
            bytes: zip(&[("mod.toml", "#".repeat(40 * 1024).as_bytes())]),
        },
    ];
    let long_name = "a".repeat(600);
    seeds.push(Seed {
        name: "long-path",
        bytes: zip(&[("mod.toml", MANIFEST), (long_name.as_str(), b"x")]),
    });
    let mut many: Vec<(String, Vec<u8>)> = Vec::new();
    many.push(("mod.toml".to_owned(), MANIFEST.to_vec()));
    for index in 0..70 {
        many.push((format!("file{index}.txt"), b"x".to_vec()));
    }
    let many_refs: Vec<(&str, &[u8])> = many
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_slice()))
        .collect();
    seeds.push(Seed {
        name: "many-entries",
        bytes: zip(&many_refs),
    });
    let big = vec![0u8; 512 * 1024];
    seeds.push(Seed {
        name: "big-file",
        bytes: zip(&[("mod.toml", MANIFEST), ("big.bin", big.as_slice())]),
    });
    let valid = zip(&[("mod.toml", MANIFEST), ("main.lua", b"print('hi')")]);
    seeds.push(Seed {
        name: "truncated",
        bytes: valid[..valid.len() / 2].to_vec(),
    });
    seeds
}

/// Every manifest input the harness starts from. Each one must be refused, so
/// a seed that starts to parse is a change worth noticing in the seed test.
pub fn manifest_seeds() -> Vec<Seed> {
    let mut seeds = vec![
        Seed {
            name: "empty",
            bytes: Vec::new(),
        },
        Seed {
            name: "not-utf8",
            bytes: b"\xff\xfe\x00schema_version = 1".to_vec(),
        },
        Seed {
            name: "nul-byte",
            bytes: b"schema_version = 1\n# \0".to_vec(),
        },
        Seed {
            name: "deep-nesting",
            bytes: format!("schema_version = 1\ndeep = {}{}", "[".repeat(64), "]".repeat(64))
                .into_bytes(),
        },
        Seed {
            name: "huge-comment",
            bytes: format!("# {}\n", "x".repeat(40 * 1024)).into_bytes(),
        },
        Seed {
            name: "huge-name",
            bytes: format!(
                "schema_version = 1\n[mod]\nid = \"seed.test\"\nname = \"{}\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.lua\"\n",
                "n".repeat(1000)
            )
            .into_bytes(),
        },
        Seed {
            name: "entry-escape",
            bytes: b"schema_version = 1\n[mod]\nid = \"seed.test\"\nname = \"Seed\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"../main.lua\"\n".to_vec(),
        },
        Seed {
            name: "many-dependencies",
            bytes: {
                let mut text = String::from(
                    "schema_version = 1\n[mod]\nid = \"seed.test\"\nname = \"Seed\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.lua\"\n[dependencies]\n",
                );
                for index in 0..1000 {
                    text.push_str(&format!("\"dep{index}\" = \"^1\"\n"));
                }
                text.into_bytes()
            },
        },
        Seed {
            name: "unknown-field",
            bytes: format!("{}\n[sneaky]\nx = 1\n", String::from_utf8_lossy(MANIFEST)).into_bytes(),
        },
        Seed {
            name: "unterminated-string",
            bytes: b"schema_version = 1\ndescription = \"never ends".to_vec(),
        },
    ];
    seeds.push(Seed {
        name: "wrong-type",
        bytes: b"schema_version = 1\n[mod]\nid = \"seed.test\"\nname = \"Seed\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.dll\"\n".to_vec(),
    });
    seeds
}

/// A helper for tests: the seeds that must be refused, as `(name, result)`.
pub fn package_seed_results() -> Vec<(&'static str, Result<(), String>)> {
    package_seeds()
        .into_iter()
        .map(|seed| (seed.name, read_package(&seed.bytes)))
        .collect()
}

/// A helper for tests: the seed names and their parse results.
pub fn manifest_seed_results() -> Vec<(&'static str, Result<(), String>)> {
    manifest_seeds()
        .into_iter()
        .map(|seed| (seed.name, read_manifest(&seed.bytes)))
        .collect()
}
