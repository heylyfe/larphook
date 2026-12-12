//! The host adapter: the only path from a mod to the game.
//!
//! Two implementations exist:
//! - [`MockHost`]: a deterministic test double. Never packaged as a game adapter.
//! - [`DetachedHost`]: what a native mod can honestly offer today. It reports
//!   build information and framework capabilities, and refuses every game
//!   operation with `UNSUPPORTED`. See `docs/UPSTREAM_ANALYSIS.md`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::thread::{self, ThreadId};

use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::lifecycle::LifecycleState;
use serde_json::Value;

pub mod audio;
pub mod clock;
pub mod draw;
pub mod input;
pub mod native;
pub mod ui;
pub mod world;
pub use audio::{AudioCall, AudioHandle, AudioHost, AudioRequest, NullAudio};
pub use clock::{ClockHost, SystemClock};
pub use draw::{DrawCall, DrawHost, NullDraw};
pub use input::{InputHost, NullInput};
pub use native::{GuardedPlugin, NativePlugin, NativePluginLoader, UnsupportedLoader};
pub use ui::{NullUi, PromptHandle, PromptSpec, RegisteredPrompt, UiHost};
pub use world::{NullWorld, PlayerView, WorldHost};

pub type RequestId = u64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    /// Monotonic presentation frame counter reported by the host.
    pub frame_index: u64,
    /// Time since the previous frame, in milliseconds.
    pub delta_ms: f32,
}

/// A read-only copy of game state. Never a pointer into game memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSnapshot {
    pub position: [f32; 3],
    pub heading: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameCommand {
    SetFieldOfView(f32),
    Named { name: String, arguments: Value },
}

/// The stable interface every adapter implements.
pub trait GameHost: Send + Sync {
    fn build_info(&self) -> BuildInfo;
    fn capabilities(&self) -> CapabilitySet;
    fn lifecycle_state(&self) -> LifecycleState;
    fn frame_info(&self) -> LarpResult<FrameInfo>;
    fn player_snapshot(&self) -> LarpResult<PlayerSnapshot>;
    fn submit_command(&self, command: GameCommand) -> LarpResult<RequestId>;
}

/// Shared lifecycle bookkeeping with transition validation.
pub struct LifecycleGuard {
    state: LifecycleState,
}

impl LifecycleGuard {
    pub fn new() -> Self {
        Self {
            state: LifecycleState::Uninitialised,
        }
    }

    pub fn state(&self) -> LifecycleState {
        self.state
    }

    pub fn transition(&mut self, next: LifecycleState) -> LarpResult<LifecycleState> {
        if !self.state.can_transition_to(next) {
            return Err(LarpError::new(
                ErrorCode::InternalError,
                format!("illegal lifecycle transition {} -> {}", self.state, next),
            ));
        }
        self.state = next;
        Ok(next)
    }
}

impl Default for LifecycleGuard {
    fn default() -> Self {
        Self::new()
    }
}

/// What a host adapter knows about the game build. An empty field means the
/// adapter does not know it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostBuild {
    pub release: String,
    pub architecture: String,
}

impl HostBuild {
    pub fn new(release: impl Into<String>, architecture: impl Into<String>) -> Self {
        Self {
            release: release.into(),
            architecture: architecture.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.release.trim().is_empty() && self.architecture.trim().is_empty()
    }
}

/// Fails every game operation, because no verified integration point exists.
pub struct DetachedHost {
    build: BuildInfo,
    capabilities: CapabilitySet,
    lifecycle: Mutex<LifecycleGuard>,
}

impl DetachedHost {
    /// A host that claims framework capabilities only.
    pub fn new(build: BuildInfo) -> Self {
        Self::with_capabilities(build, CapabilitySet::framework())
    }

    /// A host that claims the capabilities it really provides. A compatibility
    /// manifest still has to list each one, so this alone turns nothing on.
    pub fn with_capabilities(build: BuildInfo, capabilities: CapabilitySet) -> Self {
        let mut lifecycle = LifecycleGuard::new();
        let _ = lifecycle.transition(LifecycleState::Initialising);
        let _ = lifecycle.transition(LifecycleState::HostReady);
        Self {
            build,
            capabilities,
            lifecycle: Mutex::new(lifecycle),
        }
    }

    /// Add one capability the host really provides.
    pub fn with_capability(mut self, name: &str) -> Self {
        self.capabilities.insert(name);
        self
    }
}

impl GameHost for DetachedHost {
    fn build_info(&self) -> BuildInfo {
        self.build.clone()
    }

    fn capabilities(&self) -> CapabilitySet {
        self.capabilities.clone()
    }

    fn lifecycle_state(&self) -> LifecycleState {
        self.lifecycle.lock().expect("lifecycle lock").state()
    }

    fn frame_info(&self) -> LarpResult<FrameInfo> {
        Err(LarpError::unsupported("frame_info"))
    }

    fn player_snapshot(&self) -> LarpResult<PlayerSnapshot> {
        Err(LarpError::unsupported("player_snapshot"))
    }

    fn submit_command(&self, _command: GameCommand) -> LarpResult<RequestId> {
        Err(LarpError::unsupported("submit_command"))
    }
}

/// Deterministic test adapter. It models thread affinity, lifecycle gating and
/// command cancellation so integration tests exercise the real rules.
pub struct MockHost {
    build: BuildInfo,
    lifecycle: Mutex<LifecycleGuard>,
    capabilities: CapabilitySet,
    owner_thread: ThreadId,
    frame_index: Mutex<u64>,
    player: Mutex<Option<PlayerSnapshot>>,
    commands: Mutex<VecDeque<(RequestId, GameCommand)>>,
    executed: Mutex<Vec<(RequestId, GameCommand)>>,
    next_request: Mutex<u64>,
}

impl MockHost {
    pub fn new(build: BuildInfo) -> Self {
        Self {
            build,
            lifecycle: Mutex::new(LifecycleGuard::new()),
            capabilities: CapabilitySet::framework(),
            owner_thread: thread::current().id(),
            frame_index: Mutex::new(0),
            player: Mutex::new(None),
            commands: Mutex::new(VecDeque::new()),
            executed: Mutex::new(Vec::new()),
            next_request: Mutex::new(1),
        }
    }

    /// Enable a capability. Tests only.
    pub fn with_capability(mut self, name: &str) -> Self {
        self.capabilities.insert(name);
        self
    }

    pub fn transition(&self, next: LifecycleState) -> LarpResult<LifecycleState> {
        self.lifecycle
            .lock()
            .expect("lifecycle lock")
            .transition(next)
    }

    pub fn enter_world(&self, player: PlayerSnapshot) -> LarpResult<()> {
        self.transition(LifecycleState::WorldLoading)?;
        *self.player.lock().expect("player lock") = Some(player);
        self.transition(LifecycleState::WorldReady)?;
        self.transition(LifecycleState::Running).map(|_| ())
    }

    pub fn leave_world(&self) -> LarpResult<()> {
        self.transition(LifecycleState::WorldUnloading)?;
        *self.player.lock().expect("player lock") = None;
        self.commands.lock().expect("command lock").clear();
        self.transition(LifecycleState::HostReady).map(|_| ())
    }

    /// Advance the simulated presentation frame.
    pub fn advance_frame(&self) -> LarpResult<FrameInfo> {
        if !self
            .lifecycle
            .lock()
            .expect("lifecycle lock")
            .state()
            .allows_game_reads()
        {
            return Err(LarpError::new(
                ErrorCode::WorldNotReady,
                "advance_frame called outside a loaded world",
            ));
        }
        let mut index = self.frame_index.lock().expect("frame lock");
        *index += 1;
        Ok(FrameInfo {
            frame_index: *index,
            delta_ms: 16.6,
        })
    }

    pub fn pending_commands(&self) -> usize {
        self.commands.lock().expect("command lock").len()
    }

    /// The host executes queued commands for the frame.
    pub fn execute_pending(&self) -> usize {
        let mut commands = self.commands.lock().expect("command lock");
        let mut executed = self.executed.lock().expect("executed lock");
        let count = commands.len();
        while let Some(command) = commands.pop_front() {
            executed.push(command);
        }
        count
    }

    pub fn executed(&self) -> Vec<(RequestId, GameCommand)> {
        self.executed.lock().expect("executed lock").clone()
    }

    fn check_thread(&self) -> LarpResult<()> {
        if thread::current().id() != self.owner_thread {
            return Err(LarpError::new(
                ErrorCode::WrongThread,
                "game state may only be touched on the host thread",
            ));
        }
        Ok(())
    }
}

impl GameHost for MockHost {
    fn build_info(&self) -> BuildInfo {
        self.build.clone()
    }

    fn capabilities(&self) -> CapabilitySet {
        self.capabilities.clone()
    }

    fn lifecycle_state(&self) -> LifecycleState {
        self.lifecycle.lock().expect("lifecycle lock").state()
    }

    fn frame_info(&self) -> LarpResult<FrameInfo> {
        self.check_thread()?;
        if !self
            .capabilities
            .has(larphook_core::capabilities::names::FRAME_METRICS)
        {
            return Err(LarpError::unsupported("frame_metrics"));
        }
        let state = self.lifecycle_state();
        if !state.allows_game_reads() {
            return Err(LarpError::new(
                ErrorCode::WorldNotReady,
                format!("frame_info is unavailable in state {state}"),
            ));
        }
        let frame = *self.frame_index.lock().expect("frame lock");
        Ok(FrameInfo {
            frame_index: frame,
            delta_ms: 16.6,
        })
    }

    fn player_snapshot(&self) -> LarpResult<PlayerSnapshot> {
        self.check_thread()?;
        if !self
            .capabilities
            .has(larphook_core::capabilities::names::PLAYER_POSITION)
        {
            return Err(LarpError::unsupported("player.position"));
        }
        let state = self.lifecycle_state();
        if !state.allows_game_reads() {
            return Err(LarpError::new(
                ErrorCode::WorldNotReady,
                format!("no player exists in state {state}"),
            ));
        }
        self.player
            .lock()
            .expect("player lock")
            .ok_or_else(|| LarpError::new(ErrorCode::WorldNotReady, "player is not loaded"))
    }

    fn submit_command(&self, command: GameCommand) -> LarpResult<RequestId> {
        self.check_thread()?;
        let state = self.lifecycle_state();
        if !state.allows_game_commands() {
            return Err(LarpError::new(
                ErrorCode::WorldNotReady,
                format!("commands are refused in state {state}"),
            ));
        }
        let mut next = self.next_request.lock().expect("request lock");
        let id = *next;
        *next += 1;
        self.commands
            .lock()
            .expect("command lock")
            .push_back((id, command));
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn mock() -> Arc<MockHost> {
        let build = BuildInfo {
            release: "v1.3.1-amd-rc.4".to_owned(),
            architecture: "x86_64".to_owned(),
            executable_sha256: "00".repeat(32),
            executable_size: 1,
            larphook_version: "0.2.0".to_owned(),
            adapter_version: "0.2.0".to_owned(),
            capabilities: CapabilitySet::framework(),
        };
        Arc::new(MockHost::new(build))
    }

    fn loaded() -> Arc<MockHost> {
        let host = mock();
        host.transition(LifecycleState::Initialising).unwrap();
        host.transition(LifecycleState::HostReady).unwrap();
        host.enter_world(PlayerSnapshot {
            position: [1.0, 2.0, 3.0],
            heading: 0.5,
        })
        .unwrap();
        host
    }

    #[test]
    fn lifecycle_guard_refuses_impossible_transitions() {
        let host = mock();
        let error = host.transition(LifecycleState::Running).unwrap_err();
        assert_eq!(error.code, ErrorCode::InternalError);
        host.transition(LifecycleState::Initialising).unwrap();
        assert!(host.transition(LifecycleState::Stopped).is_err());
    }

    #[test]
    fn player_reads_need_a_world_and_a_capability() {
        let host = loaded();
        let error = host.player_snapshot().unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(!host.capabilities().has("player.position"));
    }

    #[test]
    fn player_reads_work_in_a_loaded_world_when_capable() {
        let host = Arc::new(
            MockHost::new(mock().build_info())
                .with_capability(larphook_core::capabilities::names::PLAYER_POSITION),
        );
        host.transition(LifecycleState::Initialising).unwrap();
        host.transition(LifecycleState::HostReady).unwrap();
        let error = host.player_snapshot().unwrap_err();
        assert_eq!(error.code, ErrorCode::WorldNotReady);
        host.enter_world(PlayerSnapshot {
            position: [4.0, 5.0, 6.0],
            heading: 1.0,
        })
        .unwrap();
        assert_eq!(host.player_snapshot().unwrap().position, [4.0, 5.0, 6.0]);
    }

    #[test]
    fn commands_are_cancelled_when_the_world_unloads() {
        let host = loaded();
        host.submit_command(GameCommand::SetFieldOfView(70.0))
            .unwrap();
        host.submit_command(GameCommand::Named {
            name: "test".to_owned(),
            arguments: Value::Null,
        })
        .unwrap();
        assert_eq!(host.pending_commands(), 2);
        host.leave_world().unwrap();
        assert_eq!(host.pending_commands(), 0);
        let error = host
            .submit_command(GameCommand::SetFieldOfView(60.0))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::WorldNotReady);
    }

    #[test]
    fn executing_commands_records_them() {
        let host = loaded();
        let id = host
            .submit_command(GameCommand::SetFieldOfView(70.0))
            .unwrap();
        assert_eq!(host.execute_pending(), 1);
        assert_eq!(host.executed(), [(id, GameCommand::SetFieldOfView(70.0))]);
    }

    #[test]
    fn a_call_from_another_thread_is_refused() {
        let host = loaded();
        let clone = Arc::clone(&host);
        let error = thread::spawn(move || clone.frame_info().unwrap_err())
            .join()
            .unwrap();
        assert_eq!(error.code, ErrorCode::WrongThread);
    }

    #[test]
    fn frames_need_a_world_and_a_claimed_capability() {
        let host = mock();
        host.transition(LifecycleState::Initialising).unwrap();
        host.transition(LifecycleState::HostReady).unwrap();
        assert_eq!(
            host.advance_frame().unwrap_err().code,
            ErrorCode::WorldNotReady
        );
        host.enter_world(PlayerSnapshot {
            position: [0.0; 3],
            heading: 0.0,
        })
        .unwrap();
        assert_eq!(host.advance_frame().unwrap().frame_index, 1);
        let error = host.frame_info().unwrap_err();
        assert_eq!(
            error.code,
            ErrorCode::Unsupported,
            "frame_metrics is not claimed"
        );
    }

    #[test]
    fn detached_host_refuses_all_game_operations() {
        let host = DetachedHost::new(mock().build_info());
        assert_eq!(host.lifecycle_state(), LifecycleState::HostReady);
        for error in [
            host.frame_info().unwrap_err(),
            host.player_snapshot().unwrap_err(),
            host.submit_command(GameCommand::SetFieldOfView(60.0))
                .unwrap_err(),
        ] {
            assert_eq!(error.code, ErrorCode::Unsupported);
        }
        assert!(!host.capabilities().has("player.position"));
    }

    #[test]
    fn detached_host_passes_through_the_capabilities_it_claims() {
        let host = DetachedHost::new(mock().build_info())
            .with_capability(larphook_core::capabilities::names::UI_OVERLAY);
        assert!(host.capabilities().has("ui.overlay"));
        assert!(host.capabilities().has("lua"));
    }

    #[test]
    fn detached_host_claims_no_game_capability_by_default() {
        let host = DetachedHost::new(mock().build_info());
        for name in larphook_core::capabilities::GAME_CAPABILITIES {
            assert!(!host.capabilities().has(name), "{name} must stay off");
        }
    }
}
