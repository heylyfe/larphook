//! Interaction prompt backend. No render or interaction hook exists yet, so
//! the only shipped backend is [`NullUi`], which records prompts and reports
//! activations on request.

use std::collections::BTreeMap;
use std::sync::Mutex;

use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// A prompt a mod asked to show near the player.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptSpec {
    pub label: String,
    /// Metres from the player at which the prompt is offered.
    pub distance: f32,
}

/// A prompt handle owned by one mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PromptHandle(pub u64);

impl PromptHandle {
    pub fn id(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredPrompt {
    pub handle: PromptHandle,
    pub spec: PromptSpec,
}

/// The prompt side of the host. A game adapter implements this only after the
/// game exposes a verified prompt or interaction hook.
pub trait UiHost: Send + Sync {
    fn add_prompt(&self, spec: PromptSpec) -> LarpResult<PromptHandle>;
    fn remove_prompt(&self, handle: PromptHandle) -> LarpResult<()>;
    fn prompts(&self) -> Vec<RegisteredPrompt>;
    /// Activations the game reported since the last call, in order.
    fn take_activated(&self) -> Vec<PromptHandle>;
}

#[derive(Debug, Default)]
struct NullUiState {
    next_handle: u64,
    prompts: BTreeMap<u64, PromptSpec>,
    activated: Vec<PromptHandle>,
}

impl NullUiState {
    fn new() -> Self {
        Self {
            next_handle: 1,
            prompts: BTreeMap::new(),
            activated: Vec::new(),
        }
    }
}

/// A backend that draws nothing and records prompts and activations.
#[derive(Debug)]
pub struct NullUi {
    state: Mutex<NullUiState>,
}

impl NullUi {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(NullUiState::new()),
        }
    }

    /// Simulate the game activating a prompt. Returns false for a handle this
    /// backend does not know.
    pub fn activate(&self, handle: PromptHandle) -> bool {
        let mut state = self.state.lock().expect("ui lock");
        if !state.prompts.contains_key(&handle.0) {
            return false;
        }
        state.activated.push(handle);
        true
    }

    pub fn len(&self) -> usize {
        self.state.lock().expect("ui lock").prompts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for NullUi {
    fn default() -> Self {
        Self::new()
    }
}

impl UiHost for NullUi {
    fn add_prompt(&self, spec: PromptSpec) -> LarpResult<PromptHandle> {
        let mut state = self.state.lock().expect("ui lock");
        let id = state.next_handle;
        state.next_handle += 1;
        state.prompts.insert(id, spec);
        Ok(PromptHandle(id))
    }

    fn remove_prompt(&self, handle: PromptHandle) -> LarpResult<()> {
        let mut state = self.state.lock().expect("ui lock");
        if state.prompts.remove(&handle.0).is_none() {
            return Err(LarpError::new(
                ErrorCode::InvalidHandle,
                format!("no prompt is registered with handle {}", handle.0),
            ));
        }
        state.activated.retain(|queued| *queued != handle);
        Ok(())
    }

    fn prompts(&self) -> Vec<RegisteredPrompt> {
        self.state
            .lock()
            .expect("ui lock")
            .prompts
            .iter()
            .map(|(id, spec)| RegisteredPrompt {
                handle: PromptHandle(*id),
                spec: spec.clone(),
            })
            .collect()
    }

    fn take_activated(&self) -> Vec<PromptHandle> {
        std::mem::take(&mut self.state.lock().expect("ui lock").activated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> PromptSpec {
        PromptSpec {
            label: "Open".to_owned(),
            distance: 2.5,
        }
    }

    #[test]
    fn prompts_are_recorded_listed_and_removed() {
        let ui = NullUi::new();
        let handle = ui.add_prompt(spec()).unwrap();
        assert_eq!(
            ui.prompts(),
            [RegisteredPrompt {
                handle,
                spec: spec()
            }]
        );
        ui.remove_prompt(handle).unwrap();
        assert!(ui.is_empty());
    }

    #[test]
    fn only_registered_prompts_can_be_activated() {
        let ui = NullUi::new();
        let handle = ui.add_prompt(spec()).unwrap();
        assert!(!ui.activate(PromptHandle(99)));
        assert!(ui.activate(handle));
        assert_eq!(ui.take_activated(), [handle]);
        assert!(ui.take_activated().is_empty());
    }

    #[test]
    fn removing_an_unknown_prompt_is_an_invalid_handle() {
        let ui = NullUi::new();
        assert_eq!(
            ui.remove_prompt(PromptHandle(4)).unwrap_err().code,
            ErrorCode::InvalidHandle
        );
    }
}
