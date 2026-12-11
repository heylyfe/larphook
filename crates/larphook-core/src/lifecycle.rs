//! Framework lifecycle states and the transitions between them.
//!
//! The states follow what upstream really provides: a native mod is loaded
//! before the title starts, and there is no world or frame callback. The
//! framework therefore stops at `HostReady` and does not pretend a world
//! exists. Later states are defined for a verified host adapter.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleState {
    Uninitialised,
    Initialising,
    HostReady,
    WorldLoading,
    WorldReady,
    Running,
    WorldUnloading,
    ShuttingDown,
    Stopped,
}

impl LifecycleState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uninitialised => "uninitialised",
            Self::Initialising => "initialising",
            Self::HostReady => "host_ready",
            Self::WorldLoading => "world_loading",
            Self::WorldReady => "world_ready",
            Self::Running => "running",
            Self::WorldUnloading => "world_unloading",
            Self::ShuttingDown => "shutting_down",
            Self::Stopped => "stopped",
        }
    }

    /// States in which game state may be queried.
    pub const fn allows_game_reads(self) -> bool {
        matches!(self, Self::WorldReady | Self::Running)
    }

    /// States in which a command may be submitted to the game.
    pub const fn allows_game_commands(self) -> bool {
        matches!(self, Self::Running)
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Stopped)
    }

    /// Whether the move from `self` to `next` is legal.
    pub const fn can_transition_to(self, next: Self) -> bool {
        use LifecycleState::*;
        matches!(
            (self, next),
            (Uninitialised, Initialising)
                | (Initialising, HostReady)
                | (Initialising, ShuttingDown)
                | (HostReady, WorldLoading)
                | (HostReady, ShuttingDown)
                | (WorldLoading, WorldReady)
                | (WorldLoading, WorldUnloading)
                | (WorldLoading, ShuttingDown)
                | (WorldReady, Running)
                | (WorldReady, WorldUnloading)
                | (Running, WorldUnloading)
                | (WorldUnloading, HostReady)
                | (WorldUnloading, ShuttingDown)
                | (ShuttingDown, Stopped)
        )
    }
}

impl fmt::Display for LifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::LifecycleState::*;
    use super::*;

    const ALL: [LifecycleState; 9] = [
        Uninitialised,
        Initialising,
        HostReady,
        WorldLoading,
        WorldReady,
        Running,
        WorldUnloading,
        ShuttingDown,
        Stopped,
    ];

    #[test]
    fn no_state_transitions_to_itself() {
        for state in ALL {
            assert!(!state.can_transition_to(state), "{state}");
        }
    }

    #[test]
    fn stopped_is_terminal() {
        for state in ALL {
            assert!(!Stopped.can_transition_to(state), "Stopped -> {state}");
        }
        assert!(Stopped.is_terminal());
    }

    #[test]
    fn happy_path_is_legal() {
        let path = [
            Uninitialised,
            Initialising,
            HostReady,
            WorldLoading,
            WorldReady,
            Running,
            WorldUnloading,
            HostReady,
            ShuttingDown,
            Stopped,
        ];
        for pair in path.windows(2) {
            assert!(
                pair[0].can_transition_to(pair[1]),
                "{} -> {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn game_reads_are_refused_before_the_world_exists() {
        for state in [
            Uninitialised,
            Initialising,
            HostReady,
            WorldLoading,
            WorldUnloading,
        ] {
            assert!(!state.allows_game_reads(), "{state}");
            assert!(!state.allows_game_commands(), "{state}");
        }
        assert!(Running.allows_game_reads());
        assert!(Running.allows_game_commands());
        assert!(WorldReady.allows_game_reads());
        assert!(!WorldReady.allows_game_commands());
    }

    #[test]
    fn skipping_states_is_refused() {
        assert!(!Initialising.can_transition_to(Running));
        assert!(!HostReady.can_transition_to(Running));
        assert!(!WorldLoading.can_transition_to(Running));
    }
}
