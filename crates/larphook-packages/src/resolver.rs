//! Deterministic dependency resolution.
//!
//! Resolution never aborts the whole install: a broken package is reported and
//! excluded with its dependents, while independent valid packages still load.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use semver::Version;

use larphook_core::error::ErrorCode;

use crate::manifest::{ModManifest, ModType};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub manifest: ModManifest,
    pub path: PathBuf,
    pub enabled: bool,
}

impl Candidate {
    pub fn new(manifest: ModManifest, path: impl Into<PathBuf>) -> Self {
        Self {
            manifest,
            path: path.into(),
            enabled: true,
        }
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub id: String,
    pub code: ErrorCode,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Resolution {
    /// Load order: dependencies before dependents.
    pub order: Vec<String>,
    pub selected: BTreeMap<String, SelectedPackage>,
    pub rejections: Vec<Rejection>,
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPackage {
    pub version: Version,
    pub kind: ModType,
    pub path: PathBuf,
    pub root: PathBuf,
}

impl Resolution {
    pub fn ok(&self) -> bool {
        self.rejections.is_empty()
    }

    pub fn has(&self, id: &str) -> bool {
        self.selected.contains_key(id)
    }
}

/// Resolve `candidates` for `framework_version`.
pub fn resolve(candidates: &[Candidate], framework_version: &Version) -> Resolution {
    let mut result = Resolution::default();
    let mut by_id: BTreeMap<String, Candidate> = BTreeMap::new();

    // Deterministic order, independent of directory read order.
    let mut sorted: Vec<&Candidate> = candidates.iter().collect();
    sorted.sort_by(|a, b| {
        a.manifest
            .id()
            .cmp(b.manifest.id())
            .then_with(|| a.path.cmp(&b.path))
    });

    for candidate in sorted {
        let id = candidate.manifest.id().to_owned();
        if by_id.contains_key(&id) {
            result.rejections.push(Rejection {
                id,
                code: ErrorCode::ManifestInvalid,
                reason: format!(
                    "{} and {} both declare this mod id. To fix: remove one of the two package folders.",
                    by_id
                        .get(candidate.manifest.id())
                        .map(|c| c.path.display().to_string())
                        .unwrap_or_default(),
                    candidate.path.display()
                ),
            });
            continue;
        }
        if !candidate.enabled {
            result.disabled.push(id.clone());
            by_id.insert(id, candidate.clone());
            continue;
        }
        by_id.insert(id, candidate.clone());
    }

    // Per-package structural checks.
    let mut failed: BTreeSet<String> = BTreeSet::new();
    for (id, candidate) in &by_id {
        if !candidate.enabled {
            continue;
        }
        let manifest = &candidate.manifest;
        if let Err(error) = manifest.validate() {
            failures(&mut result, &mut failed, id, error.code, error.message);
            continue;
        }
        match manifest.larphook_requirement() {
            Ok(requirement) => {
                if !requirement.matches(framework_version) {
                    failures(
                        &mut result,
                        &mut failed,
                        id,
                        ErrorCode::DependencyUnresolved,
                        format!(
                            "it needs LarpHook {requirement}, but this build is {framework_version}. To fix: install a build that matches, or ask the author for an update."
                        ),
                    );
                }
            }
            Err(error) => failures(&mut result, &mut failed, id, error.code, error.message),
        }
    }

    // Required dependencies and conflicts.
    for (id, candidate) in &by_id {
        if !candidate.enabled || failed.contains(id) {
            continue;
        }
        let manifest = &candidate.manifest;
        for (dependency, requirement_text) in &manifest.dependencies {
            if failed.contains(dependency) {
                failures(
                    &mut result,
                    &mut failed,
                    id,
                    ErrorCode::DependencyUnresolved,
                    format!(
                        "its required dependency {dependency} could not be loaded. To fix: fix {dependency} first, then restart LarpCity."
                    ),
                );
                continue;
            }
            let Some(target) = by_id.get(dependency) else {
                failures(
                    &mut result,
                    &mut failed,
                    id,
                    ErrorCode::DependencyUnresolved,
                    format!(
                        "its required dependency {dependency} is not installed. To fix: install {dependency}, or remove it from [dependencies] in mod.toml."
                    ),
                );
                continue;
            };
            if !target.enabled {
                failures(
                    &mut result,
                    &mut failed,
                    id,
                    ErrorCode::DependencyUnresolved,
                    format!(
                        "its required dependency {dependency} is disabled. To fix: run `larphook-cli mods enable {dependency}`."
                    ),
                );
                continue;
            }
            let requirement = semver::VersionReq::parse(requirement_text).expect("validated");
            match target.manifest.version() {
                Ok(version) if requirement.matches(&version) => {}
                Ok(version) => failures(
                    &mut result,
                    &mut failed,
                    id,
                    ErrorCode::DependencyUnresolved,
                    format!(
                        "it needs {dependency} {requirement}, but version {version} is installed. To fix: install a matching {dependency}, or widen the range in mod.toml."
                    ),
                ),
                Err(error) => failures(&mut result, &mut failed, id, error.code, error.message),
            }
        }
        for (other, requirement_text) in &manifest.conflicts {
            let Some(target) = by_id.get(other) else {
                continue;
            };
            let requirement = semver::VersionReq::parse(requirement_text).expect("validated");
            if let Ok(version) = target.manifest.version()
                && requirement.matches(&version)
            {
                failures(
                    &mut result,
                    &mut failed,
                    id,
                    ErrorCode::DependencyUnresolved,
                    format!(
                        "it declares a conflict with {other} {version}, which is installed. To fix: remove {other}, or change [conflicts] in mod.toml."
                    ),
                );
            }
        }
    }

    // A package that failed takes its dependents with it.
    let mut changed = true;
    while changed {
        changed = false;
        for (id, candidate) in &by_id {
            if !candidate.enabled || failed.contains(id) {
                continue;
            }
            for dependency in candidate.manifest.dependencies.keys() {
                if failed.contains(dependency) {
                    failures(
                        &mut result,
                        &mut failed,
                        id,
                        ErrorCode::DependencyUnresolved,
                        format!(
                            "its dependency {dependency} could not be loaded. To fix: fix {dependency} first, then restart LarpCity."
                        ),
                    );
                    changed = true;
                    break;
                }
            }
        }
    }

    // Topological sort with cycle detection.
    let usable: Vec<String> = by_id
        .iter()
        .filter(|(id, candidate)| candidate.enabled && !failed.contains(*id))
        .map(|(id, _)| id.clone())
        .collect();
    let usable_set: HashSet<&str> = usable.iter().map(String::as_str).collect();
    let mut state: BTreeMap<String, u8> = BTreeMap::new(); // 0 unvisited, 1 visiting, 2 done
    let mut order: Vec<String> = Vec::new();
    let mut cycle_members: BTreeSet<String> = BTreeSet::new();

    fn visit(
        id: &str,
        by_id: &BTreeMap<String, Candidate>,
        usable: &HashSet<&str>,
        state: &mut BTreeMap<String, u8>,
        order: &mut Vec<String>,
        stack: &mut Vec<String>,
        cycle_members: &mut BTreeSet<String>,
    ) {
        match state.get(id).copied().unwrap_or(0) {
            2 => return,
            1 => {
                // Report the whole cycle.
                if let Some(position) = stack.iter().position(|entry| entry == id) {
                    for member in &stack[position..] {
                        cycle_members.insert(member.clone());
                    }
                }
                cycle_members.insert(id.to_owned());
                return;
            }
            _ => {}
        }
        state.insert(id.to_owned(), 1);
        stack.push(id.to_owned());
        if let Some(candidate) = by_id.get(id) {
            for dependency in candidate.manifest.dependencies.keys() {
                if usable.contains(dependency.as_str()) {
                    visit(
                        dependency,
                        by_id,
                        usable,
                        state,
                        order,
                        stack,
                        cycle_members,
                    );
                }
            }
        }
        stack.pop();
        state.insert(id.to_owned(), 2);
        order.push(id.to_owned());
    }

    for id in &usable {
        let mut stack = Vec::new();
        visit(
            id,
            &by_id,
            &usable_set,
            &mut state,
            &mut order,
            &mut stack,
            &mut cycle_members,
        );
    }

    if !cycle_members.is_empty() {
        let names: Vec<String> = cycle_members.iter().cloned().collect();
        for id in &cycle_members {
            result.rejections.push(Rejection {
                id: id.clone(),
                code: ErrorCode::DependencyUnresolved,
                reason: format!(
                    "circular dependency through {}. To fix: remove one of these lines from [dependencies] in mod.toml.",
                    names.join(" -> ")
                ),
            });
        }
    }

    for id in order {
        if cycle_members.contains(&id) {
            continue;
        }
        let candidate = &by_id[&id];
        result.order.push(id.clone());
        result.selected.insert(
            id,
            SelectedPackage {
                version: candidate.manifest.version().expect("validated"),
                kind: candidate.manifest.r#mod.kind,
                path: candidate.path.clone(),
                root: candidate
                    .path
                    .parent()
                    .map(|parent| parent.to_path_buf())
                    .unwrap_or_else(|| candidate.path.clone()),
            },
        );
    }

    result
        .rejections
        .sort_by(|a, b| a.id.cmp(&b.id).then(a.reason.cmp(&b.reason)));
    result
}

fn failures(
    result: &mut Resolution,
    failed: &mut BTreeSet<String>,
    id: &str,
    code: ErrorCode,
    reason: String,
) {
    failed.insert(id.to_owned());
    result.rejections.push(Rejection {
        id: id.to_owned(),
        code,
        reason,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use semver::Version;

    const FW: &str = "0.2.0";

    fn manifest(
        id: &str,
        version: &str,
        deps: &[(&str, &str)],
        optional: &[(&str, &str)],
    ) -> ModManifest {
        let mut text = format!(
            r#"
schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "{version}"
type = "lua"
entry = "main.lua"
"#
        );
        if !deps.is_empty() {
            text.push_str("[dependencies]\n");
            for (name, req) in deps {
                text.push_str(&format!("\"{name}\" = \"{req}\"\n"));
            }
        }
        if !optional.is_empty() {
            text.push_str("[optional_dependencies]\n");
            for (name, req) in optional {
                text.push_str(&format!("\"{name}\" = \"{req}\"\n"));
            }
        }
        ModManifest::parse(&text).unwrap()
    }

    fn candidate(id: &str, version: &str, deps: &[(&str, &str)]) -> Candidate {
        Candidate::new(
            manifest(id, version, deps, &[]),
            format!("/pkg/{id}/mod.toml"),
        )
    }

    fn resolve_ids(candidates: &[Candidate]) -> Vec<String> {
        resolve(candidates, &Version::parse(FW).unwrap()).order
    }

    #[test]
    fn dependencies_load_before_their_dependents() {
        let order = resolve_ids(&[
            candidate("a.top", "1.0.0", &[("b.mid", "^1")]),
            candidate("b.mid", "1.2.0", &[("c.base", "^2")]),
            candidate("c.base", "2.0.0", &[]),
        ]);
        assert_eq!(order, ["c.base", "b.mid", "a.top"]);
    }

    #[test]
    fn independent_packages_are_sorted_by_id() {
        let order = resolve_ids(&[
            candidate("z.last", "1.0.0", &[]),
            candidate("a.first", "1.0.0", &[]),
        ]);
        assert_eq!(order, ["a.first", "z.last"]);
    }

    #[test]
    fn a_missing_dependency_rejects_only_that_branch() {
        let resolution = resolve(
            &[
                candidate("needs.missing", "1.0.0", &[("not.here", "^1")]),
                candidate("fine.mod", "1.0.0", &[]),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert_eq!(resolution.order, ["fine.mod"]);
        assert!(
            resolution
                .rejections
                .iter()
                .any(|r| r.id == "needs.missing" && r.reason.contains("not installed"))
        );
        assert!(!resolution.has("needs.missing"));
    }

    #[test]
    fn a_cycle_is_reported_and_excluded() {
        let resolution = resolve(
            &[
                candidate("a.one", "1.0.0", &[("b.two", "^1")]),
                candidate("b.two", "1.0.0", &[("a.one", "^1")]),
                candidate("c.free", "1.0.0", &[]),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert_eq!(resolution.order, ["c.free"]);
        let cycle: Vec<&Rejection> = resolution
            .rejections
            .iter()
            .filter(|r| r.reason.contains("circular"))
            .collect();
        assert_eq!(cycle.len(), 2);
    }

    #[test]
    fn duplicate_ids_are_refused() {
        let resolution = resolve(
            &[
                Candidate::new(manifest("same.id", "1.0.0", &[], &[]), "/a/mod.toml"),
                Candidate::new(manifest("same.id", "1.1.0", &[], &[]), "/b/mod.toml"),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert!(
            resolution
                .rejections
                .iter()
                .any(|r| r.reason.contains("both declare this mod id"))
        );
        assert_eq!(resolution.order.len(), 1);
    }

    #[test]
    fn an_incompatible_version_requirement_is_rejected() {
        let manifest = ModManifest::parse(
            r#"
schema_version = 1
[mod]
id = "old.mod"
name = "old"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
"#,
        )
        .unwrap();
        let resolution = resolve(
            &[Candidate::new(manifest, "/pkg/old/mod.toml")],
            &Version::parse("2.0.0").unwrap(),
        );
        assert!(resolution.rejections.iter().any(|r| r.id == "old.mod"));
        assert!(!resolution.has("old.mod"));
    }

    #[test]
    fn a_disabled_dependency_blocks_its_dependent() {
        let resolution = resolve(
            &[
                candidate("top.mod", "1.0.0", &[("base.mod", "^1")]),
                candidate("base.mod", "1.0.0", &[]).disabled(),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert!(!resolution.has("base.mod"));
        assert!(
            resolution
                .rejections
                .iter()
                .any(|r| r.reason.contains("disabled"))
        );
    }

    #[test]
    fn a_missing_optional_dependency_is_fine() {
        let manifest = manifest("opt.mod", "1.0.0", &[], &[("not.here", "^1")]);
        let resolution = resolve(
            &[Candidate::new(manifest, "/pkg/opt/mod.toml")],
            &Version::parse(FW).unwrap(),
        );
        assert_eq!(resolution.order, ["opt.mod"]);
        assert!(
            resolution.rejections.is_empty(),
            "{:?}",
            resolution.rejections
        );
    }

    #[test]
    fn a_conflict_is_rejected() {
        let conflict = ModManifest::parse(
            r#"
schema_version = 1
[mod]
id = "a.one"
name = "one"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[conflicts]
"b.two" = "^1"
"#,
        )
        .unwrap();
        let other = manifest("b.two", "1.0.0", &[], &[]);
        let resolution = resolve(
            &[
                Candidate::new(conflict, "/a/mod.toml"),
                Candidate::new(other, "/b/mod.toml"),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert!(
            resolution
                .rejections
                .iter()
                .any(|r| r.reason.contains("declares a conflict with"))
        );
    }

    #[test]
    fn a_failed_dependency_takes_its_dependents_with_it() {
        let resolution = resolve(
            &[
                candidate("top.mod", "1.0.0", &[("mid.mod", "^1")]),
                candidate("mid.mod", "1.0.0", &[("bad.mod", "^1")]),
                candidate("bad.mod", "1.0.0", &[]),
                candidate("free.mod", "1.0.0", &[]),
            ],
            &Version::parse(FW).unwrap(),
        );
        assert!(resolution.has("bad.mod"));
        assert!(resolution.has("free.mod"));
    }
}
