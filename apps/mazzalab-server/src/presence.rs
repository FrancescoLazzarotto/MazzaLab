//! Who is connected, and which cue each of them has open for editing: shown
//! to the others so two people do not work on the same cue by accident. It
//! is a courtesy, not a lock: nothing is refused.

use std::sync::{Arc, Mutex, PoisonError};

use mazzalab_core::CueId;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::actor::Update;

/// The longest a name is kept, in characters.
const MAX_NAME: usize = 32;

/// One connected client.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Peer {
    pub id: u64,
    pub name: String,
    /// What the client may do: `view`, `control` or `edit`.
    pub role: &'static str,
    /// The cue it has open in the inspector in edit mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editing: Option<CueId>,
    /// The client has said who it is. Those that never do (a stage window,
    /// a script) are connected but are not listed.
    #[serde(skip)]
    listed: bool,
}

/// Who is connected and whether the show is locked, as it is sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Roster {
    pub peers: Vec<Peer>,
    /// The name of whoever locked the show against changes, if it is locked.
    pub locked: Option<String>,
}

#[derive(Debug)]
pub struct Presence {
    peers: Mutex<(u64, Vec<Peer>)>,
    locked: Mutex<Option<String>>,
    updates: broadcast::Sender<Update>,
}

impl Presence {
    pub fn new(updates: broadcast::Sender<Update>) -> Arc<Self> {
        Arc::new(Self {
            peers: Mutex::new((0, Vec::new())),
            locked: Mutex::new(None),
            updates,
        })
    }

    /// Adds a client until the guard is dropped.
    pub fn join(self: &Arc<Self>, role: &'static str) -> PresenceGuard {
        let id = {
            let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
            peers.0 += 1;
            let id = peers.0;
            peers.1.push(Peer {
                id,
                name: format!("Guest {id}"),
                role,
                editing: None,
                listed: false,
            });
            id
        };
        self.changed();
        PresenceGuard {
            id,
            presence: Arc::clone(self),
        }
    }

    /// Everyone connected now who has said who they are, in the order they came.
    pub fn peers(&self) -> Vec<Peer> {
        self.peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .iter()
            .filter(|peer| peer.listed)
            .cloned()
            .collect()
    }

    /// Who locked the show, if it is locked.
    pub fn locked(&self) -> Option<String> {
        self.locked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Locks the show against changes (`Some(name)`) or lets it be changed
    /// again (`None`).
    pub fn set_locked(&self, by: Option<String>) {
        let changed = {
            let mut locked = self.locked.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = *locked != by;
            *locked = by;
            changed
        };
        if changed {
            self.changed();
        }
    }

    pub fn roster(&self) -> Roster {
        Roster {
            peers: self.peers(),
            locked: self.locked(),
        }
    }

    fn changed(&self) {
        let _ = self.updates.send(Update::Presence(Arc::new(self.roster())));
    }
}

/// A client's place in the list; leaving it removes the client.
#[derive(Debug)]
pub struct PresenceGuard {
    id: u64,
    presence: Arc<Presence>,
}

impl PresenceGuard {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The name the others see this client by.
    pub fn name(&self) -> String {
        self.presence
            .peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .iter()
            .find(|peer| peer.id == self.id)
            .map(|peer| peer.name.clone())
            .unwrap_or_default()
    }

    /// The client's role, which may change with the passcodes.
    pub fn set_role(&self, role: &'static str) {
        self.update(|peer| {
            let changed = peer.role != role;
            peer.role = role;
            changed
        });
    }

    /// What the client says about itself: its name (kept if empty) and the
    /// cue it has open.
    pub fn set(&self, name: Option<&str>, editing: Option<CueId>) {
        self.update(|peer| {
            let mut changed = peer.editing != editing || !peer.listed;
            peer.listed = true;
            peer.editing = editing;
            if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
                let name: String = name.chars().take(MAX_NAME).collect();
                changed |= peer.name != name;
                peer.name = name;
            }
            changed
        });
    }

    fn update(&self, change: impl FnOnce(&mut Peer) -> bool) {
        let changed = {
            let mut peers = self
                .presence
                .peers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            peers
                .1
                .iter_mut()
                .find(|peer| peer.id == self.id)
                .is_some_and(change)
        };
        if changed {
            self.presence.changed();
        }
    }
}

impl Drop for PresenceGuard {
    fn drop(&mut self) {
        self.presence
            .peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .retain(|peer| peer.id != self.id);
        self.presence.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_come_and_go_and_say_what_they_edit() {
        let (updates, mut heard) = broadcast::channel(16);
        let presence = Presence::new(updates);
        let anna = presence.join("edit");
        let bruno = presence.join("view");
        // Until a client says who it is, it is connected but not listed.
        assert!(presence.peers().is_empty());
        anna.set(None, None);
        bruno.set(None, None);
        assert_eq!(presence.peers().len(), 2);
        assert_eq!(presence.peers()[0].name, format!("Guest {}", anna.id()));

        let cue = CueId::new();
        anna.set(Some("  Anna  "), Some(cue));
        let peers = presence.peers();
        assert_eq!(
            (peers[0].name.as_str(), peers[0].editing),
            ("Anna", Some(cue))
        );
        // The same thing again is not news; an empty name changes nothing.
        let before = heard.len();
        anna.set(Some(""), Some(cue));
        assert_eq!(heard.len(), before);
        assert_eq!(presence.peers()[0].name, "Anna");

        // A long name is cut.
        bruno.set(Some(&"x".repeat(100)), None);
        assert_eq!(presence.peers()[1].name.chars().count(), MAX_NAME);

        bruno.set_role("control");
        assert_eq!(presence.peers()[1].role, "control");
        presence.set_locked(Some("Anna".to_owned()));
        assert_eq!(presence.roster().locked.as_deref(), Some("Anna"));
        presence.set_locked(None);
        assert_eq!(presence.locked(), None);
        drop(anna);
        let peers = presence.peers();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].id, bruno.id());
        assert!(matches!(heard.try_recv(), Ok(Update::Presence(_))));
    }
}
