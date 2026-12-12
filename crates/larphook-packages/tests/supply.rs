//! Dependency policy: duplicate crate versions, licences and known advisories.
//!
//! The policy lives in `tools/supply-policy.toml` and `tools/advisories.toml`.
//! This test reads `cargo metadata` for the real licence and version of every
//! registry crate, so it needs no extra toolchain and runs in normal CI.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
struct Policy {
    allowed_licenses: Vec<String>,
    #[serde(default)]
    duplicate: Vec<Duplicate>,
}

#[derive(Debug, Deserialize)]
struct Duplicate {
    #[serde(rename = "crate")]
    name: String,
    versions: Vec<String>,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct AdvisoryFile {
    updated: String,
    #[serde(default)]
    advisory: Vec<Advisory>,
}

#[derive(Debug, Deserialize)]
struct Advisory {
    id: String,
    #[serde(rename = "crate")]
    name: String,
    versions: Vec<String>,
    summary: String,
    status: String,
    #[serde(default)]
    reason: String,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/<name> has a grandparent")
        .to_path_buf()
}

fn metadata() -> &'static Value {
    static META: OnceLock<Value> = OnceLock::new();
    META.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let output = Command::new(cargo)
            .args(["metadata", "--format-version", "1", "--locked"])
            .current_dir(repo_root())
            .output()
            .expect("run cargo metadata");
        assert!(
            output.status.success(),
            "cargo metadata failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON")
    })
}

#[derive(Debug, Clone)]
struct Package {
    name: String,
    version: String,
    license: Option<String>,
}

/// Every crate that comes from a registry. A workspace path crate is ours and
/// is not subject to the dependency licence policy.
fn registry_packages() -> Vec<Package> {
    metadata()["packages"]
        .as_array()
        .expect("packages is a list")
        .iter()
        .filter(|package| !package["source"].is_null())
        .map(|package| Package {
            name: package["name"].as_str().unwrap_or_default().to_owned(),
            version: package["version"].as_str().unwrap_or_default().to_owned(),
            license: package["license"].as_str().map(str::to_owned),
        })
        .collect()
}

fn policy() -> Policy {
    let path = repo_root().join("tools").join("supply-policy.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn advisories() -> AdvisoryFile {
    let path = repo_root().join("tools").join("advisories.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

// ---- Duplicate versions -----------------------------------------------------

#[test]
fn no_unlisted_duplicate_crate_versions() {
    let policy = policy();
    let mut versions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in registry_packages() {
        versions
            .entry(package.name)
            .or_default()
            .insert(package.version);
    }
    let allowed: BTreeMap<&str, BTreeSet<String>> = policy
        .duplicate
        .iter()
        .map(|entry| {
            assert!(
                !entry.reason.trim().is_empty(),
                "the duplicate entry for {} has no reason",
                entry.name
            );
            (
                entry.name.as_str(),
                entry.versions.iter().cloned().collect::<BTreeSet<_>>(),
            )
        })
        .collect();

    for (name, found) in &versions {
        if found.len() < 2 {
            continue;
        }
        match allowed.get(name.as_str()) {
            Some(expected) if expected == found => {}
            Some(expected) => panic!(
                "{name} is locked at {found:?} but the policy allows only {expected:?}; update the policy with a reason"
            ),
            None => panic!(
                "{name} has {} versions ({found:?}); keep one version or add a reasoned entry to tools/supply-policy.toml",
                found.len()
            ),
        }
    }

    for entry in &policy.duplicate {
        let found = versions.get(&entry.name).map(|set| set.len()).unwrap_or(0);
        assert!(
            found > 1,
            "the policy allows a duplicate {}, but the lock has {found} version(s); delete the stale entry",
            entry.name
        );
    }
}

// ---- Licences ---------------------------------------------------------------

fn allowed_set(policy: &Policy) -> BTreeSet<String> {
    policy
        .allowed_licenses
        .iter()
        .map(|licence| licence.to_ascii_lowercase())
        .collect()
}

fn tokenize(expression: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(expression.len() * 2);
    for character in expression.chars() {
        match character {
            '(' | ')' => {
                spaced.push(' ');
                spaced.push(character);
                spaced.push(' ');
            }
            // Old crates write `MIT/Apache-2.0`, which offers a choice.
            '/' => spaced.push_str(" OR "),
            _ => spaced.push(character),
        }
    }
    spaced
        .split_whitespace()
        .map(|token| {
            if token.eq_ignore_ascii_case("OR")
                || token.eq_ignore_ascii_case("AND")
                || token.eq_ignore_ascii_case("WITH")
            {
                token.to_ascii_uppercase()
            } else {
                token.to_ascii_lowercase()
            }
        })
        .collect()
}

/// Parse an SPDX expression. An OR is true when any branch is allowed; an AND
/// is true only when every branch is allowed. `WITH` is treated as an AND with
/// the exception, so `Apache-2.0 WITH LLVM-exception` needs both.
fn license_allowed(expression: &str, allowed: &BTreeSet<String>) -> bool {
    let tokens = tokenize(expression);
    let mut parser = LicenseParser {
        tokens: &tokens,
        position: 0,
        allowed,
    };
    let value = parser.expression();
    value && parser.position == parser.tokens.len()
}

struct LicenseParser<'a> {
    tokens: &'a [String],
    position: usize,
    allowed: &'a BTreeSet<String>,
}

impl LicenseParser<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.position).map(String::as_str)
    }

    fn expression(&mut self) -> bool {
        let mut value = self.term();
        while self.peek() == Some("OR") {
            self.position += 1;
            value = self.term() || value;
        }
        value
    }

    fn term(&mut self) -> bool {
        let mut value = self.factor();
        while matches!(self.peek(), Some("AND") | Some("WITH")) {
            self.position += 1;
            value = self.factor() && value;
        }
        value
    }

    fn factor(&mut self) -> bool {
        match self.peek() {
            Some("(") => {
                self.position += 1;
                let value = self.expression();
                if self.peek() == Some(")") {
                    self.position += 1;
                }
                value
            }
            Some(token) if !matches!(token, ")" | "OR" | "AND" | "WITH") => {
                let value = self.allowed.contains(token);
                self.position += 1;
                value
            }
            _ => false,
        }
    }
}

#[test]
fn the_licence_rule_refuses_a_single_copyleft_choice() {
    let allowed = allowed_set(&policy());
    assert!(license_allowed("MIT", &allowed));
    assert!(license_allowed("MIT OR Apache-2.0", &allowed));
    assert!(license_allowed(
        "(MIT OR Apache-2.0) AND Unicode-3.0",
        &allowed
    ));
    assert!(license_allowed("MIT OR GPL-3.0-only", &allowed));
    assert!(!license_allowed("GPL-3.0-only", &allowed));
    assert!(!license_allowed("LGPL-2.1-or-later", &allowed));
    assert!(!license_allowed("Apache-2.0 AND GPL-3.0-only", &allowed));
    assert!(!license_allowed("", &allowed));
}

#[test]
fn every_dependency_uses_an_allowed_licence() {
    let policy = policy();
    let allowed = allowed_set(&policy);
    for package in registry_packages() {
        let Some(expression) = package.license else {
            panic!("{} {} declares no licence", package.name, package.version);
        };
        assert!(
            license_allowed(&expression, &allowed),
            "{} {} uses {expression}, which is not allowed; do not add a copyleft dependency",
            package.name,
            package.version
        );
    }
}

// ---- Advisories -------------------------------------------------------------

#[test]
fn no_open_advisory_matches_a_locked_version() {
    let file = advisories();
    assert!(
        file.updated.starts_with("20"),
        "tools/advisories.toml needs an ISO date"
    );
    let packages = registry_packages();
    for advisory in &file.advisory {
        let matched: Vec<&Package> = packages
            .iter()
            .filter(|package| {
                package.name == advisory.name && advisory.versions.contains(&package.version)
            })
            .collect();
        match advisory.status.as_str() {
            "open" => assert!(
                matched.is_empty(),
                "{}: {} {} is affected ({}). Update the crate or record a reason with status = \"not_used\"",
                advisory.id,
                advisory.name,
                advisory.versions.join(", "),
                advisory.summary
            ),
            "not_used" => {
                assert!(
                    !advisory.reason.trim().is_empty(),
                    "{} has status not_used and no reason",
                    advisory.id
                );
                assert!(
                    !matched.is_empty(),
                    "{} no longer matches a locked {:?} version; delete the stale entry",
                    advisory.id,
                    advisory.name
                );
            }
            other => panic!("{} has unknown status {other:?}", advisory.id),
        }
    }
}
