// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! What happens to a Steam game without the script asking: a player enters or leaves the lobby, lobby
//! data changes, a chat message arrives, a friend invites the player or asks to join, the overlay
//! opens. A backend [`emit`]s these as it runs its callbacks; the script reads them with
//! `Steam.takeEvents()` (JSON, oldest first), so a game reacts once instead of polling `lobby()`.
//!
//! The host also hands over what the game was *launched* with: Steam starts a game from an invite
//! or a friend's "Join Game" with `+connect_lobby <id>` or `+connect <text>` (`Steam.launchLobby()`,
//! `Steam.launchConnect()`).

use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;

/// Why a lobby member is no longer in the lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftReason {
    Left,
    Disconnected,
    Kicked,
    Banned,
}

impl LeftReason {
    pub fn as_str(self) -> &'static str {
        match self {
            LeftReason::Left => "left",
            LeftReason::Disconnected => "disconnected",
            LeftReason::Kicked => "kicked",
            LeftReason::Banned => "banned",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A player entered the lobby (`name` as Steam knows it, "" when it doesn't yet).
    MemberJoined { lobby: u64, user: u64, name: String },
    MemberLeft {
        lobby: u64,
        user: u64,
        name: String,
        reason: LeftReason,
    },
    /// The lobby's data changed (`member` 0), or one member's data did.
    LobbyData { lobby: u64, member: u64 },
    Chat {
        lobby: u64,
        user: u64,
        name: String,
        text: String,
    },
    /// A friend invited the player to a lobby.
    Invited { from: u64, lobby: u64 },
    /// The player accepted an invite, or chose "Join Game" on a friend in a lobby, while the game
    /// runs: the game decides whether to `joinLobby`.
    JoinRequested { lobby: u64, friend: u64 },
    /// The player chose "Join Game" on a friend whose rich presence `connect` is `connect`.
    ConnectRequested { friend: u64, connect: String },
    /// The Steam overlay opened or closed.
    Overlay { active: bool },
}

/// A Steam id as the string scripts get (0 is "none": the empty string).
fn id_text(id: u64) -> String {
    if id == 0 {
        String::new()
    } else {
        id.to_string()
    }
}

impl Event {
    pub fn to_json(&self) -> Value {
        match self {
            Event::MemberJoined { lobby, user, name } => json!({
                "type": "memberJoined", "lobby": id_text(*lobby), "user": id_text(*user), "name": name,
            }),
            Event::MemberLeft {
                lobby,
                user,
                name,
                reason,
            } => json!({
                "type": "memberLeft", "lobby": id_text(*lobby), "user": id_text(*user), "name": name,
                "reason": reason.as_str(),
            }),
            Event::LobbyData { lobby, member } => json!({
                "type": "lobbyData", "lobby": id_text(*lobby), "member": id_text(*member),
            }),
            Event::Chat {
                lobby,
                user,
                name,
                text,
            } => json!({
                "type": "chat", "lobby": id_text(*lobby), "user": id_text(*user), "name": name, "text": text,
            }),
            Event::Invited { from, lobby } => json!({
                "type": "invited", "from": id_text(*from), "lobby": id_text(*lobby),
            }),
            Event::JoinRequested { lobby, friend } => json!({
                "type": "joinRequested", "lobby": id_text(*lobby), "friend": id_text(*friend),
            }),
            Event::ConnectRequested { friend, connect } => json!({
                "type": "connectRequested", "friend": id_text(*friend), "connect": connect,
            }),
            Event::Overlay { active } => json!({ "type": "overlay", "active": active }),
        }
    }
}

/// More events than this are dropped from the front: a game that never reads them can't grow the
/// queue without bound.
const LIMIT: usize = 512;

/// Lobby chat that starts with this is WebRTC signalling (`platypus_net_webrtc`'s `LobbySignaller`
/// writes it), not talk: scripts never see it, the host's signaller reads it with
/// [`take_signals`].
pub const SIGNAL_PREFIX: &str = "rtc:";

#[derive(Default)]
struct State {
    queue: VecDeque<Event>,
    /// (sender, text) of the signalling chat, oldest first.
    signals: VecDeque<(u64, String)>,
    launch_lobby: u64,
    launch_connect: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Queues an event for the script (a backend, while it runs its callbacks).
pub fn emit(event: Event) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Event::Chat { user, text, .. } = &event
            && text.starts_with(SIGNAL_PREFIX)
        {
            if s.signals.len() >= LIMIT {
                s.signals.pop_front();
            }
            s.signals.push_back((*user, text.clone()));
            return;
        }
        if s.queue.len() >= LIMIT {
            s.queue.pop_front();
        }
        s.queue.push_back(event);
    });
}

/// Takes every queued event, oldest first.
pub fn take() -> Vec<Event> {
    STATE.with(|s| s.borrow_mut().queue.drain(..).collect())
}

/// Takes the signalling chat that arrived (sender, text), oldest first.
pub fn take_signals() -> Vec<(u64, String)> {
    STATE.with(|s| s.borrow_mut().signals.drain(..).collect())
}

/// The events as the JSON text a script reads: an array of objects with a `type`.
pub fn events_json(events: &[Event]) -> String {
    Value::Array(events.iter().map(Event::to_json).collect()).to_string()
}

/// What the game was launched with (the host reads the command line at start).
pub fn set_launch(lobby: Option<u64>, connect: Option<String>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.launch_lobby = lobby.unwrap_or(0);
        s.launch_connect = connect.unwrap_or_default();
    });
}

/// The lobby id a launch asked to join (`+connect_lobby <id>`), 0 for none.
pub fn launch_lobby() -> u64 {
    STATE.with(|s| s.borrow().launch_lobby)
}

/// The text of a launch from a friend's "Join Game" (`+connect <text>`), "" for none.
pub fn launch_connect() -> String {
    STATE.with(|s| s.borrow().launch_connect.clone())
}

/// Finds `+connect_lobby <id>` and `+connect <text>` in a command line.
pub fn parse_launch(args: &[String]) -> (Option<u64>, Option<String>) {
    let (mut lobby, mut connect) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "+connect_lobby" => lobby = it.next().and_then(|v| v.parse::<u64>().ok()),
            "+connect" => connect = it.next().cloned(),
            _ => {}
        }
    }
    (lobby, connect)
}

/// Forgets everything (a test).
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    // M8-RTC-18
    #[test]
    fn signalling_chat_goes_to_the_host_and_never_to_scripts() {
        reset();
        let chat = |user, text: &str| Event::Chat {
            lobby: 7,
            user,
            name: String::new(),
            text: text.into(),
        };
        emit(chat(9, "gg"));
        emit(chat(9, "rtc:5:{\"k\":\"offer\"}"));
        emit(chat(8, "rtc:6:x"));
        assert_eq!(take().len(), 1, "only the talk reaches scripts");
        assert_eq!(
            take_signals(),
            vec![
                (9, "rtc:5:{\"k\":\"offer\"}".to_string()),
                (8, "rtc:6:x".to_string())
            ]
        );
        assert!(take_signals().is_empty());
    }

    // M8-STM-15
    #[test]
    fn events_are_taken_once_oldest_first_and_read_as_json() {
        reset();
        emit(Event::MemberJoined {
            lobby: 7,
            user: 9,
            name: "Ada".into(),
        });
        emit(Event::Chat {
            lobby: 7,
            user: 9,
            name: "Ada".into(),
            text: "hi".into(),
        });
        let events = take();
        assert_eq!(events.len(), 2);
        assert!(take().is_empty(), "taken once");
        let json: Value = serde_json::from_str(&events_json(&events)).unwrap();
        assert_eq!(json[0]["type"], "memberJoined");
        assert_eq!(json[0]["user"], "9");
        assert_eq!(json[1]["text"], "hi");
        // A zero id is "none", the empty string, as everywhere in the namespace.
        assert_eq!(
            Event::LobbyData {
                lobby: 7,
                member: 0
            }
            .to_json()["member"],
            ""
        );
    }

    // M8-STM-15
    #[test]
    fn a_game_that_never_reads_its_events_cannot_grow_the_queue_without_bound() {
        reset();
        for i in 0..(LIMIT as u64 + 50) {
            emit(Event::Overlay { active: i % 2 == 0 });
        }
        assert_eq!(take().len(), LIMIT);
    }

    // M8-STM-15
    #[test]
    fn the_launch_command_line_gives_a_lobby_or_a_connect_text() {
        let args = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(
            parse_launch(&args("game.exe +connect_lobby 109775 -x")),
            (Some(109775), None)
        );
        assert_eq!(
            parse_launch(&args("game.exe +connect room42")),
            (None, Some("room42".to_string()))
        );
        assert_eq!(
            parse_launch(&args("game.exe +connect_lobby nope")),
            (None, None)
        );
        assert_eq!(parse_launch(&args("game.exe")), (None, None));
        set_launch(Some(5), Some("x".into()));
        assert_eq!((launch_lobby(), launch_connect()), (5, "x".to_string()));
        reset();
        assert_eq!((launch_lobby(), launch_connect()), (0, String::new()));
    }
}
