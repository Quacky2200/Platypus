// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Signalling: how the offer, the answer and the ICE candidates reach the other peer before any
//! connection exists. The transport only needs "send this text to that address" and "what arrived";
//! a lobby's chat gives it (`LobbyChat`), and so does the in-memory hub the tests use.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// Carries signalling text between peers. Addresses are the signalling network's own ids (a Steam
/// id for a lobby), unrelated to the transport's `PeerId`s. Polled from the game's thread.
pub trait Signaller: Send {
    /// Sends `text` to the peer at `to`. Lost messages are not retried: the transport's connect
    /// timeout ends the attempt.
    fn send(&mut self, to: u64, text: &str);
    /// What arrived since the last call, as (sender, text), in order.
    fn poll(&mut self) -> Vec<(u64, String)>;
}

/// A group chat everyone in a lobby reads (Steam's `SendLobbyChatMsg`): no addressing of its own,
/// and the sender is whatever the service says it is.
pub trait LobbyChat: Send {
    /// This player's id in the lobby.
    fn me(&self) -> u64;
    /// Sends `text` to every member (the sender gets it back too).
    fn broadcast(&mut self, text: &str);
    /// The messages that arrived, as (sender, text).
    fn poll(&mut self) -> Vec<(u64, String)>;
}

/// The marker that tells signalling from the lobby's other chat.
const PREFIX: &str = "rtc:";

/// A [`Signaller`] over a [`LobbyChat`]: each message is `rtc:<to>:<text>`, and members ignore
/// what is not for them (and any chat that isn't signalling, so game chat can share the lobby).
pub struct LobbySignaller<C: LobbyChat> {
    chat: C,
}

impl<C: LobbyChat> LobbySignaller<C> {
    pub fn new(chat: C) -> Self {
        LobbySignaller { chat }
    }

    /// The chat underneath (a game's own messages still go through it).
    pub fn chat_mut(&mut self) -> &mut C {
        &mut self.chat
    }
}

impl<C: LobbyChat> Signaller for LobbySignaller<C> {
    fn send(&mut self, to: u64, text: &str) {
        self.chat.broadcast(&format!("{PREFIX}{to}:{text}"));
    }

    fn poll(&mut self) -> Vec<(u64, String)> {
        let me = self.chat.me();
        self.chat
            .poll()
            .into_iter()
            .filter(|(from, _)| *from != me)
            .filter_map(|(from, text)| {
                let rest = text.strip_prefix(PREFIX)?;
                let (to, body) = rest.split_once(':')?;
                (to.parse::<u64>().ok()? == me).then(|| (from, body.to_string()))
            })
            .collect()
    }
}

type Mailboxes = Arc<Mutex<HashMap<u64, VecDeque<(u64, String)>>>>;

/// An in-memory signalling network: every [`MemorySignaller`] made by one hub reaches the others.
#[derive(Clone, Default)]
pub struct MemoryHub {
    boxes: Mailboxes,
}

impl MemoryHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// The endpoint at address `id`.
    pub fn endpoint(&self, id: u64) -> MemorySignaller {
        self.boxes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id)
            .or_default();
        MemorySignaller {
            me: id,
            boxes: self.boxes.clone(),
        }
    }
}

/// One address on a [`MemoryHub`].
pub struct MemorySignaller {
    me: u64,
    boxes: Mailboxes,
}

impl Signaller for MemorySignaller {
    fn send(&mut self, to: u64, text: &str) {
        let mut boxes = self.boxes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(q) = boxes.get_mut(&to) {
            q.push_back((self.me, text.to_string()));
        }
    }

    fn poll(&mut self) -> Vec<(u64, String)> {
        let mut boxes = self.boxes.lock().unwrap_or_else(|e| e.into_inner());
        boxes
            .get_mut(&self.me)
            .map(|q| q.drain(..).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lobby chat that echoes every broadcast to all members, like Steam's.
    struct Room {
        me: u64,
        log: Arc<Mutex<Vec<(u64, String)>>>,
        seen: usize,
    }

    impl LobbyChat for Room {
        fn me(&self) -> u64 {
            self.me
        }
        fn broadcast(&mut self, text: &str) {
            self.log.lock().unwrap().push((self.me, text.to_string()));
        }
        fn poll(&mut self) -> Vec<(u64, String)> {
            let log = self.log.lock().unwrap();
            let out = log[self.seen..].to_vec();
            self.seen = log.len();
            out
        }
    }

    // M8-RTC-10
    #[test]
    fn a_lobby_signaller_delivers_only_to_the_addressee_and_ignores_other_chat() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mk = |me| {
            LobbySignaller::new(Room {
                me,
                log: log.clone(),
                seen: 0,
            })
        };
        let (mut a, mut b, mut c) = (mk(1), mk(2), mk(3));
        a.chat_mut().broadcast("hello everyone");
        a.send(2, "offer: {\"x\":1}");
        assert_eq!(b.poll(), vec![(1, "offer: {\"x\":1}".to_string())]);
        assert!(c.poll().is_empty(), "not for the third member");
        assert!(a.poll().is_empty(), "nor echoed back to the sender");
    }

    // M8-RTC-11
    #[test]
    fn a_memory_hub_routes_by_address() {
        let hub = MemoryHub::new();
        let (mut a, mut b) = (hub.endpoint(1), hub.endpoint(2));
        a.send(2, "hi");
        a.send(9, "nobody");
        assert_eq!(b.poll(), vec![(1, "hi".to_string())]);
        assert!(b.poll().is_empty());
    }
}
