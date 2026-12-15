//! The `compatibility.toml` shipped in `package/mods/LarpHook` must match
//! this loader build, or the log always reports an unknown build.

use std::path::Path;

use larphook_core::buildinfo::CompatibilityManifest;

#[test]
fn the_shipped_compatibility_manifest_matches_this_loader() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../package/mods/LarpHook/compatibility.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("read {}: {error}", path.display());
    });
    let manifest = CompatibilityManifest::parse(&text).expect("the shipped manifest must parse");
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.build.architecture, "x86_64");
    assert_eq!(
        manifest.build.adapter_version,
        env!("CARGO_PKG_VERSION"),
        "update [build] adapter_version when the workspace version changes"
    );
    assert!(
        !manifest.build.release.trim().is_empty(),
        "[build] release must name a LarpCity release"
    );
    assert!(
        !manifest
            .capabilities
            .get("ui.overlay")
            .copied()
            .unwrap_or(false),
        "LarpCity gives mods no draw hook, so ui.overlay must stay false"
    );
    assert!(
        !manifest
            .capabilities
            .get("frame_metrics")
            .copied()
            .unwrap_or(false),
        "LarpCity gives mods no frame callback, so frame_metrics must stay false"
    );
    for name in [
        "input.keyboard",
        "player.position",
        "camera.control",
        "vehicle.management",
        "world.entities",
    ] {
        assert!(
            !manifest.capabilities.get(name).copied().unwrap_or(false),
            "LarpCity gives mods no game state hook, so {name} must stay false"
        );
    }
}
