// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Voice`: voice chat between the players of a `Network` session (design
//! `docs/research/webrtc-voice.md`). The microphone, the Opus codec and the mixer are Rust's; scripts
//! hold player ids and numbers. The packets travel as `NetHost` messages (a client sends to the
//! server, which relays them to the other players), so voice works over every transport.
//!
//! Scripts call [`voice_api`]; the app serves `start` / `stop` / `attach` ([`take_requests`]: it
//! opens the microphone and plays each speaker on the mixer) and installs the codec with
//! [`install`]; `network::update` moves the packets in and out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use platypus_voice::Voice;
use ts_api::ts_api;

/// What scripts asked for that only the app can do.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Open the microphone and start the codec.
    Start,
    Stop,
    /// Play `player`'s voice on audio bus or emitter `emitter` (`None`: the master, not positioned).
    Attach {
        player: u32,
        emitter: Option<f64>,
    },
    /// List the input devices again (the app answers with [`set_devices`]).
    RefreshDevices,
    /// Use the input device with this name (empty: the default), reopening it if it runs.
    SetInput(String),
}

#[derive(Default)]
struct State {
    /// Who is in the game, by player id (0 is the server's player), with their names.
    roster: HashMap<u32, String>,
    devices: Vec<String>,
    input: String,
    level: f64,
    voice: Option<Arc<Voice>>,
    requests: Vec<Request>,
    error: String,
    /// Where each speaker plays: `None` is the master.
    routes: HashMap<u32, Option<f64>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

// ---- for the app and the network ------------------------------------------------------------

/// What scripts asked for since the last call.
pub fn take_requests() -> Vec<Request> {
    with(|s| std::mem::take(&mut s.requests))
}

/// Puts the codec in place (`None`: voice is off, or why not in `error`).
pub fn install(voice: Option<Arc<Voice>>, error: &str) {
    with(|s| {
        s.voice = voice;
        s.error = error.to_owned();
    });
}

/// The input devices the app found.
pub fn set_devices(devices: Vec<String>) {
    with(|s| s.devices = devices);
}

/// The microphone's level (RMS, 0 to 1) while it runs.
pub fn set_level(level: f64) {
    with(|s| s.level = level);
}

/// The device the game chose (empty: the default).
pub fn input() -> String {
    with(|s| s.input.clone())
}

/// The codec while voice is on.
pub fn current() -> Option<Arc<Voice>> {
    with(|s| s.voice.clone())
}

/// Where `player` plays (`None` outer: nowhere set yet; `Some(None)`: the master).
pub fn route(player: u32) -> Option<Option<f64>> {
    with(|s| s.routes.get(&player).copied())
}

/// The host's side of the codec: encoded packets to send, and a received one to play. Called by
/// `network::update` with the host's events.
pub fn pending_packets() -> Vec<Vec<u8>> {
    current().map_or_else(Vec::new, |v| v.take_outgoing())
}

pub fn receive(speaker: u32, bytes: &[u8]) {
    if let Some(v) = current() {
        v.receive(speaker, bytes);
    }
}

pub fn player_gone(player: u32) {
    if let Some(v) = current() {
        v.remove_peer(player);
    }
    with(|s| {
        s.routes.remove(&player);
        s.roster.remove(&player);
    });
}

/// The session ended: nobody is in the game any more.
pub fn roster_clear() {
    with(|s| s.roster.clear());
}

/// A player is in the game (told by the server, or joined here).
pub fn roster_add(player: u32, name: &str) {
    with(|s| s.roster.insert(player, name.to_owned()));
}

/// Back to a fresh state (tests, a new game).
pub fn reset() {
    with(|s| *s = State::default());
}

#[ts_api(namespace = "Voice")]
pub mod voice_api {
    use super::*;

    /// Starts voice chat: opens the default microphone and sends what it hears (above a quiet
    /// threshold) to the other players of the `Network` session, and plays what they say. Call it
    /// once; it works before, during and after `Network.connect` / `startServer`. False (see
    /// `lastError`) when this build has no Opus, or the microphone can't open.
    pub fn start() -> bool {
        with(|s| {
            s.error.clear();
            s.requests.push(Request::Start);
        });
        true
    }

    /// Stops voice chat and closes the microphone.
    pub fn stop() {
        with(|s| s.requests.push(Request::Stop));
    }

    /// Whether the microphone and codec are running.
    pub fn is_active() -> bool {
        with(|s| s.voice.is_some())
    }

    /// Why `start` failed, or an empty string.
    pub fn last_error() -> String {
        with(|s| s.error.clone())
    }

    /// Asks for the list of input devices (microphones) again; `inputDevices` has it from the next
    /// frame. Call it when the game opens its settings, and once at start-up.
    pub fn refresh_devices() {
        with(|s| s.requests.push(Request::RefreshDevices));
    }

    /// The names of the input devices found by the last `refreshDevices`.
    pub fn input_devices() -> Vec<String> {
        with(|s| s.devices.clone())
    }

    /// Chooses the microphone by name (one of `inputDevices`; an empty name or one that is gone
    /// means the default). A running microphone is reopened on it.
    pub fn set_input(name: &str) {
        with(|s| {
            s.input = name.to_owned();
            s.requests.push(Request::SetInput(name.to_owned()));
        });
    }

    /// The chosen microphone's name (empty: the default).
    pub fn input_name() -> String {
        with(|s| s.input.clone())
    }

    /// How loud the microphone is now, 0 to 1 (RMS): for a meter. Zero while voice is off.
    pub fn input_level() -> f64 {
        with(|s| if s.voice.is_some() { s.level } else { 0.0 })
    }

    /// Mutes or unmutes this player's microphone.
    pub fn set_muted(muted: bool) {
        if let Some(v) = current() {
            v.set_muted(muted);
        }
    }

    pub fn is_muted() -> bool {
        current().is_some_and(|v| v.muted())
    }

    /// Push to talk: with `false` nothing is sent (open microphone is `true`, the default).
    pub fn set_transmit(on: bool) {
        if let Some(v) = current() {
            v.set_transmit(on);
        }
    }

    /// The microphone's gain, 1 as it is (0 to 8).
    pub fn set_input_gain(gain: f64) {
        if let Some(v) = current() {
            v.set_input_gain(gain as f32);
        }
    }

    /// Whether `player` (0: the server) spoke just now. Use for a talking icon.
    pub fn is_speaking(player: f64) -> bool {
        current().is_some_and(|v| v.speaking(Some(player as u32)))
    }

    /// The other players in the game, in id order, as the server told this player (a client is told
    /// everyone already there when it joins, and each later joiner; 0 is the server's own player, named
    /// by `Network.setLocalName`). Not this player: use `Network.localPlayer()`. On the server it is
    /// everyone who joined. A list of who can be heard, with `playerName`.
    pub fn players() -> Vec<f64> {
        with(|s| {
            let mut v: Vec<u32> = s.roster.keys().copied().collect();
            v.sort_unstable();
            v.into_iter().map(f64::from).collect()
        })
    }

    /// The name `player` joined with (empty when unknown).
    pub fn player_name(player: f64) -> String {
        with(|s| s.roster.get(&(player as u32)).cloned().unwrap_or_default())
    }

    /// The players heard from so far (0 is the server), for a list of who can talk. A client does not
    /// otherwise know who else is in the game.
    pub fn speakers() -> Vec<f64> {
        current().map_or_else(Vec::new, |v| {
            v.speakers().into_iter().map(f64::from).collect()
        })
    }

    /// Whether this player spoke just now.
    pub fn is_self_speaking() -> bool {
        current().is_some_and(|v| v.speaking(None))
    }

    /// How loud `player` is for this player (0 to 2, 1 as sent).
    pub fn set_volume(player: f64, volume: f64) {
        if let Some(v) = current() {
            v.set_volume(player as u32, volume as f32);
        }
    }

    /// Mutes or unmutes `player` for this player only.
    pub fn set_player_muted(player: f64, muted: bool) {
        if let Some(v) = current() {
            v.set_peer_muted(player as u32, muted);
        }
    }

    /// Plays `player`'s voice through audio emitter or bus `emitter` (an `AudioEmitter` or bus id
    /// from the audio API), so it is positioned in the world, filtered and mixed like any sound.
    /// Without it a voice plays on the master, flat.
    pub fn attach(player: f64, emitter: f64) {
        with(|s| {
            s.routes.insert(player as u32, Some(emitter));
            s.requests.push(Request::Attach {
                player: player as u32,
                emitter: Some(emitter),
            });
        });
    }

    /// Plays `player`'s voice on the master again.
    pub fn detach(player: f64) {
        with(|s| {
            s.routes.insert(player as u32, None);
            s.requests.push(Request::Attach {
                player: player as u32,
                emitter: None,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::voice_api as v;
    use super::*;

    // M8-VOX-07
    #[test]
    fn requests_queue_for_the_app_and_calls_without_a_codec_do_nothing() {
        reset();
        assert!(!v::is_active());
        v::set_muted(true);
        v::set_volume(3.0, 0.5);
        assert!(!v::is_muted() && !v::is_speaking(3.0) && !v::is_self_speaking());
        assert!(v::start());
        v::attach(3.0, 12.0);
        v::detach(4.0);
        v::stop();
        assert_eq!(
            take_requests(),
            vec![
                Request::Start,
                Request::Attach {
                    player: 3,
                    emitter: Some(12.0)
                },
                Request::Attach {
                    player: 4,
                    emitter: None
                },
                Request::Stop,
            ]
        );
        assert_eq!(route(3), Some(Some(12.0)));
        assert_eq!(route(4), Some(None));
        assert_eq!(route(5), None);
        assert!(take_requests().is_empty());
    }

    // M8-VOX-12
    #[test]
    fn the_microphone_choice_and_device_list_go_through_the_app() {
        reset();
        assert!(v::input_devices().is_empty());
        v::refresh_devices();
        v::set_input("USB Mic");
        assert_eq!(v::input_name(), "USB Mic");
        assert_eq!(
            take_requests(),
            vec![Request::RefreshDevices, Request::SetInput("USB Mic".into())]
        );
        set_devices(vec!["USB Mic".into(), "Built-in".into()]);
        assert_eq!(v::input_devices(), vec!["USB Mic", "Built-in"]);
        // The meter reads zero while voice is off, whatever the app last saw.
        set_level(0.5);
        assert_eq!(v::input_level(), 0.0);
    }

    // M8-VOX-16
    #[test]
    fn the_roster_lists_the_other_players_by_name_until_they_leave_or_the_session_ends() {
        reset();
        assert!(v::players().is_empty());
        roster_add(0, "Hosty");
        roster_add(2, "Zed");
        roster_add(1, "Amy");
        assert_eq!(v::players(), vec![0.0, 1.0, 2.0]);
        assert_eq!(v::player_name(2.0), "Zed");
        assert_eq!(v::player_name(9.0), "");
        player_gone(1);
        assert_eq!(v::players(), vec![0.0, 2.0]);
        roster_clear();
        assert!(v::players().is_empty());
    }

    // M8-VOX-08
    #[test]
    fn with_a_codec_installed_mute_and_speaking_work() {
        reset();
        let Ok(voice) = Voice::new() else {
            // No Opus in this build: nothing to test beyond the refusal.
            assert!(platypus_voice::available().is_err());
            return;
        };
        install(Some(voice.clone()), "");
        assert!(v::is_active());
        v::set_muted(true);
        assert!(v::is_muted());
        v::set_muted(false);
        voice.push_input(48_000, 1, &vec![0.4; 960 * 3]);
        let packets = pending_packets();
        assert!(!packets.is_empty());
        assert!(v::is_self_speaking());
        receive(9, &packets[0]);
        assert!(v::is_speaking(9.0));
        player_gone(9);
        assert!(!v::is_speaking(9.0));
        install(None, "no microphone");
        assert_eq!(v::last_error(), "no microphone");
    }
}
