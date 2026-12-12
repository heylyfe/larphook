//! Development-mode file watching for the `packages` folder.
//!
//! The watcher turns filesystem events into at most one change per package per
//! burst: it collects events until the folder has been quiet for
//! [`DEBOUNCE`], then reports each affected package once. A change while the
//! game is not in development mode never reaches this module.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// How long the folder must be quiet before a change is reported. Editors
/// often write a file more than once (a temp file and a rename), so a short
/// wait collapses those writes into one reload.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// One thing the runtime must act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchChange {
    /// A package folder changed. `config_only` is true when only that mod's
    /// `config.toml` was touched, so the runtime can compare the bytes.
    Folder { folder: String, config_only: bool },
    /// `larphook-cli mods reload` asked for this mod by id.
    Marker(String),
}

/// A recursive watcher on the packages folder.
///
/// [`PackageWatcher::start`] fails when the platform has no working watcher;
/// the runtime then keeps the marker-file polling behaviour.
pub struct PackageWatcher {
    root: PathBuf,
    /// Dropping the watcher stops the events; the field must stay alive.
    _watcher: RecommendedWatcher,
    /// Each event with the time it arrived, so the debounce is measured from
    /// the write, not from the next poll.
    events: Receiver<(Instant, notify::Result<Event>)>,
    pending: BTreeMap<String, bool>,
    markers: BTreeSet<String>,
    last_event: Option<Instant>,
}

impl PackageWatcher {
    pub fn start(root: &Path) -> Result<Self, String> {
        let (sender, events) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = sender.send((Instant::now(), event));
        })
        .map_err(|error| format!("could not create a file watcher: {error}"))?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|error| format!("could not watch {}: {error}", root.display()))?;
        Ok(Self {
            root: root.to_path_buf(),
            _watcher: watcher,
            events,
            pending: BTreeMap::new(),
            markers: BTreeSet::new(),
            last_event: None,
        })
    }

    /// Collect events and return the changes that are ready.
    ///
    /// A package change waits until the folder has been quiet for
    /// [`DEBOUNCE`]. A reload marker is returned at once.
    pub fn poll(&mut self) -> Vec<WatchChange> {
        loop {
            match self.events.try_recv() {
                Ok((at, Ok(event))) => self.record(at, event),
                // A watcher error (for example a folder that went away) is not
                // fatal: the next change is still reported.
                Ok((_, Err(_))) => {}
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        let mut changes: Vec<WatchChange> = self
            .markers
            .iter()
            .cloned()
            .map(WatchChange::Marker)
            .collect();
        self.markers.clear();
        let quiet = self.last_event.is_some_and(|at| at.elapsed() >= DEBOUNCE);
        if quiet {
            for (folder, config_only) in std::mem::take(&mut self.pending) {
                changes.push(WatchChange::Folder {
                    folder,
                    config_only,
                });
            }
            self.last_event = None;
        }
        changes
    }

    fn record(&mut self, at: Instant, event: Event) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        let removed = matches!(event.kind, EventKind::Remove(_));
        for path in event.paths {
            let Ok(relative) = path.strip_prefix(&self.root) else {
                continue;
            };
            let mut components = relative.components();
            let Some(first) = components.next() else {
                continue;
            };
            let first = first.as_os_str().to_string_lossy().into_owned();
            let rest = components
                .next()
                .map(|part| part.as_os_str().to_string_lossy().into_owned());
            if rest.is_none() {
                // A file or folder directly inside `packages/`.
                if let Some(id) = first.strip_prefix(".reload-") {
                    if removed {
                        // Our own removal of the marker.
                        continue;
                    }
                    let _ = std::fs::remove_file(&path);
                    self.markers.insert(id.to_owned());
                    continue;
                }
                if first.starts_with('.') {
                    continue;
                }
            } else if first.starts_with('.') {
                continue;
            }
            let config_only = rest.as_deref().is_some_and(|name| name == "config.toml");
            let entry = self.pending.entry(first).or_insert(true);
            if !config_only {
                *entry = false;
            }
            self.last_event = Some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_does_not_exist_cannot_be_watched() {
        // `start` fails, so the runtime keeps the marker polling fallback.
        let dir = tempfile::tempdir().unwrap();
        assert!(PackageWatcher::start(&dir.path().join("missing")).is_err());
    }
}
