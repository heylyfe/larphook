//! Audio backend trait. No game hook exists yet, so the only shipped backend
//! is [`NullAudio`], which records what a mod asked for and plays nothing.

use std::collections::BTreeMap;
use std::sync::Mutex;

use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// One `Larp.Audio.play` request, already checked against the mod's limits.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioRequest {
    /// Package-relative name, for example `sounds/click.ogg`.
    pub name: String,
    /// Linear gain, 0.0..=1.0.
    pub volume: f32,
    pub looping: bool,
}

/// A playback handle owned by one mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AudioHandle(pub u64);

/// What a backend did. The null backend keeps the list so tests can assert it.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioCall {
    Play(AudioRequest),
    Stop(AudioHandle),
    SetMasterVolume(f32),
}

/// The audio side of the host. A game adapter implements this only after the
/// game exposes a verified audio interface.
pub trait AudioHost: Send + Sync {
    fn play(&self, request: AudioRequest) -> LarpResult<AudioHandle>;
    fn stop(&self, handle: AudioHandle) -> LarpResult<()>;
    fn set_master_volume(&self, volume: f32) -> LarpResult<()>;
    fn master_volume(&self) -> f32;
}

#[derive(Debug)]
struct NullAudioState {
    next_handle: u64,
    master_volume: f32,
    playing: BTreeMap<u64, AudioRequest>,
    calls: Vec<AudioCall>,
}

impl Default for NullAudioState {
    fn default() -> Self {
        Self {
            next_handle: 1,
            master_volume: 1.0,
            playing: BTreeMap::new(),
            calls: Vec::new(),
        }
    }
}

/// A backend that plays nothing and records every call.
#[derive(Debug, Default)]
pub struct NullAudio {
    state: Mutex<NullAudioState>,
}

impl NullAudio {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every call, in order.
    pub fn calls(&self) -> Vec<AudioCall> {
        self.state.lock().expect("audio lock").calls.clone()
    }

    /// The sounds this backend believes are playing.
    pub fn playing(&self) -> Vec<(AudioHandle, AudioRequest)> {
        self.state
            .lock()
            .expect("audio lock")
            .playing
            .iter()
            .map(|(id, request)| (AudioHandle(*id), request.clone()))
            .collect()
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().expect("audio lock");
        state.calls.clear();
        state.playing.clear();
    }

    fn invalid(message: impl Into<String>) -> LarpError {
        LarpError::new(ErrorCode::InvalidArgument, message)
    }
}

impl AudioHost for NullAudio {
    fn play(&self, request: AudioRequest) -> LarpResult<AudioHandle> {
        if !request.volume.is_finite() || !(0.0..=1.0).contains(&request.volume) {
            return Err(Self::invalid("volume must be between 0 and 1"));
        }
        let mut state = self.state.lock().expect("audio lock");
        let id = state.next_handle;
        state.next_handle += 1;
        state.calls.push(AudioCall::Play(request.clone()));
        state.playing.insert(id, request);
        Ok(AudioHandle(id))
    }

    fn stop(&self, handle: AudioHandle) -> LarpResult<()> {
        let mut state = self.state.lock().expect("audio lock");
        if state.playing.remove(&handle.0).is_none() {
            return Err(LarpError::new(
                ErrorCode::InvalidHandle,
                format!("no sound is playing with handle {}", handle.0),
            ));
        }
        state.calls.push(AudioCall::Stop(handle));
        Ok(())
    }

    fn set_master_volume(&self, volume: f32) -> LarpResult<()> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(Self::invalid("master volume must be between 0 and 1"));
        }
        let mut state = self.state.lock().expect("audio lock");
        state.master_volume = volume;
        state.calls.push(AudioCall::SetMasterVolume(volume));
        Ok(())
    }

    fn master_volume(&self) -> f32 {
        self.state.lock().expect("audio lock").master_volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> AudioRequest {
        AudioRequest {
            name: "sounds/click.ogg".to_owned(),
            volume: 0.5,
            looping: false,
        }
    }

    #[test]
    fn the_null_backend_records_what_was_asked() {
        let audio = NullAudio::new();
        let handle = audio.play(request()).unwrap();
        audio.stop(handle).unwrap();
        audio.set_master_volume(0.25).unwrap();
        assert_eq!(
            audio.calls(),
            [
                AudioCall::Play(request()),
                AudioCall::Stop(handle),
                AudioCall::SetMasterVolume(0.25),
            ]
        );
        assert!(audio.playing().is_empty());
        assert!((audio.master_volume() - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn stopping_an_unknown_handle_is_an_invalid_handle() {
        let audio = NullAudio::new();
        let error = audio.stop(AudioHandle(9)).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidHandle);
    }

    #[test]
    fn a_master_volume_outside_the_range_is_refused() {
        let audio = NullAudio::new();
        assert_eq!(
            audio.set_master_volume(2.0).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert!((audio.master_volume() - 1.0).abs() < f32::EPSILON);
    }
}
