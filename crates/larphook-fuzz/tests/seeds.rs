//! The deterministic list of nasty inputs, run by every `cargo test`.
//!
//! A seed that panics fails here. A seed that starts to parse is not a bug,
//! but the test says so: the package seeds must all be refused.

use std::panic::{self, AssertUnwindSafe};

use larphook_fuzz::{
    manifest_seed_results, package_seed_results, read_manifest, read_package, run_manifest,
    run_package,
};

#[test]
fn every_package_seed_is_refused_without_a_panic() {
    let results = package_seed_results();
    assert!(results.len() >= 15, "the seed list is too short");
    for (name, result) in results {
        assert!(result.is_err(), "package seed {name} was accepted");
        let message = result.unwrap_err();
        assert!(!message.is_empty(), "package seed {name} has no reason");
    }
}

#[test]
fn every_manifest_seed_is_refused_without_a_panic() {
    let results = manifest_seed_results();
    assert!(results.len() >= 8, "the seed list is too short");
    for (name, result) in results {
        assert!(result.is_err(), "manifest seed {name} was accepted");
    }
}

#[test]
fn mutations_do_not_panic() {
    for seed in larphook_fuzz::package_seeds() {
        let result = panic::catch_unwind(AssertUnwindSafe(|| read_package(&seed.bytes)));
        assert!(result.is_ok(), "package seed {} panicked", seed.name);
    }
    for seed in larphook_fuzz::manifest_seeds() {
        let result = panic::catch_unwind(AssertUnwindSafe(|| read_manifest(&seed.bytes)));
        assert!(result.is_ok(), "manifest seed {} panicked", seed.name);
    }
}

#[test]
fn a_short_run_finds_nothing() {
    let package = run_package(0.5, 0x5eed);
    assert!(package.is_clean(), "{:?}", package.finding);
    assert!(package.iterations > 0, "the package harness did no work");
    let manifest = run_manifest(0.5, 0x5eed);
    assert!(manifest.is_clean(), "{:?}", manifest.finding);
    assert!(manifest.iterations > 0, "the manifest harness did no work");
}
