//! The capability registry. A capability is available only after its
//! implementation is verified; unknown names are reported as unavailable.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Framework-owned capabilities (implemented by LarpHook itself).
pub mod names {
    pub const LOGGING: &str = "logging";
    pub const TIMERS: &str = "timers";
    pub const EVENTS: &str = "events";
    pub const STORAGE: &str = "storage";
    pub const CONFIG: &str = "config";
    pub const LUA: &str = "lua";
    pub const DIAGNOSTICS: &str = "diagnostics";
    pub const PACKAGES: &str = "packages";
    pub const ASSETS: &str = "assets";
    pub const AUDIO: &str = "audio";
    pub const UI_PROMPTS: &str = "ui.prompts";
    pub const FRAME_METRICS: &str = "frame_metrics";
    pub const INPUT_KEYBOARD: &str = "input.keyboard";
    pub const UI_OVERLAY: &str = "ui.overlay";
    pub const PLAYER_POSITION: &str = "player.position";
    pub const CAMERA_CONTROL: &str = "camera.control";
    pub const VEHICLE_MANAGEMENT: &str = "vehicle.management";
    pub const WORLD_ENTITIES: &str = "world.entities";
}

/// Capabilities that this build provides from framework code alone.
pub const FRAMEWORK_CAPABILITIES: &[&str] = &[
    names::LOGGING,
    names::TIMERS,
    names::EVENTS,
    names::STORAGE,
    names::CONFIG,
    names::LUA,
    names::DIAGNOSTICS,
    names::PACKAGES,
    names::ASSETS,
    names::AUDIO,
    names::UI_PROMPTS,
];

/// Capabilities that need a verified host integration point.
pub const GAME_CAPABILITIES: &[&str] = &[
    names::FRAME_METRICS,
    names::INPUT_KEYBOARD,
    names::UI_OVERLAY,
    names::PLAYER_POSITION,
    names::CAMERA_CONTROL,
    names::VEHICLE_MANAGEMENT,
    names::WORLD_ENTITIES,
];

/// An ordered set of available capability names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilitySet {
    entries: BTreeSet<String>,
}

impl CapabilitySet {
    pub fn new() -> Self {
        Self::default()
    }

    /// The set this build really implements without a game hook.
    pub fn framework() -> Self {
        let mut set = Self::new();
        for name in FRAMEWORK_CAPABILITIES {
            set.insert(*name);
        }
        set
    }

    pub fn insert(&mut self, name: impl Into<String>) -> bool {
        self.entries.insert(name.into())
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains(name)
    }

    /// Remove a capability. Used by tests that check a refused call.
    pub fn remove(&mut self, name: &str) -> bool {
        self.entries.remove(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    pub fn to_vec(&self) -> Vec<String> {
        self.entries.iter().cloned().collect()
    }

    /// Keep only capabilities that are both listed here and enabled in a
    /// compatibility manifest.
    pub fn retain_verified(&mut self, manifest: &std::collections::BTreeMap<String, bool>) {
        self.entries
            .retain(|name| manifest.get(name).copied().unwrap_or(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn framework_set_has_no_game_capabilities() {
        let set = CapabilitySet::framework();
        assert!(set.has(names::LOGGING));
        assert!(set.has(names::LUA));
        for name in GAME_CAPABILITIES {
            assert!(!set.has(name), "{name} must not be claimed");
        }
    }

    #[test]
    fn audio_and_prompts_are_framework_capabilities() {
        let set = CapabilitySet::framework();
        assert!(set.has(names::AUDIO));
        assert!(set.has(names::UI_PROMPTS));
    }

    #[test]
    fn a_capability_can_be_removed() {
        let mut set = CapabilitySet::framework();
        assert!(set.remove(names::AUDIO));
        assert!(!set.has(names::AUDIO));
        assert!(!set.remove(names::AUDIO));
    }

    #[test]
    fn unknown_capability_is_unavailable() {
        assert!(!CapabilitySet::framework().has("player.teleport"));
    }

    #[test]
    fn manifest_false_removes_a_capability() {
        let mut set = CapabilitySet::framework();
        let manifest: BTreeMap<String, bool> = [
            (names::LUA.to_owned(), false),
            (names::TIMERS.to_owned(), true),
        ]
        .into();
        set.retain_verified(&manifest);
        assert!(!set.has(names::LUA));
        assert!(set.has(names::TIMERS));
        assert!(
            !set.has(names::LOGGING),
            "names absent from the manifest are unavailable"
        );
    }

    #[test]
    fn set_serialises_as_a_sorted_array() {
        let set = CapabilitySet::framework();
        let json = serde_json::to_string(&set).unwrap();
        assert!(json.starts_with('['), "{json}");
        let parsed: CapabilitySet = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, set);
    }
}
