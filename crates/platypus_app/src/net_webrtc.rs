// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The WebRTC half of `Network`: a server over data channels (`Network.startWebRtcServer`) and
//! clients that connect to a Steam id (`Network.connect("webrtc:<id>")`). The transport is
//! `platypus_net_webrtc`'s; its offers, answers and ICE candidates travel as chat messages of the
//! Steam lobby both players are in (`steam_events::take_signals`), so the lobby is the signalling
//! server and no address or port is shared. Everything above the transport is the same as over
//! QUIC or Steam networking.

use platypus_net::Transport;

/// `webrtc:<Steam id>`: `None` when `text` is not a WebRTC address at all, `Some(Err(..))` when it
/// is one that cannot be read.
pub(crate) fn parse_address(text: &str) -> Option<Result<u64, String>> {
    let id = text.strip_prefix("webrtc:")?;
    Some(match id.parse::<u64>() {
        Ok(id) if id != 0 => Ok(id),
        _ => Err(format!(
            "webrtc:<Steam id>: {id:?} is not a Steam id (a number, as Steam.userId() or a lobby's owner gives)"
        )),
    })
}

/// The lobby's chat as `platypus_net_webrtc` reads it.
#[cfg(feature = "webrtc")]
struct SteamChat {
    me: u64,
}

#[cfg(feature = "webrtc")]
impl platypus_net_webrtc::LobbyChat for SteamChat {
    fn me(&self) -> u64 {
        self.me
    }
    fn broadcast(&mut self, text: &str) {
        if !platypus_engine_api::steam::steam_api::send_lobby_message(text) {
            tracing::debug!("webrtc: the lobby chat refused a signalling message");
        }
    }
    fn poll(&mut self) -> Vec<(u64, String)> {
        platypus_engine_api::steam_events::take_signals()
    }
}

/// A transport signalling through the current lobby, or why there can't be one.
#[cfg(feature = "webrtc")]
fn transport(
    config: platypus_net_webrtc::WebRtcConfig,
) -> Result<platypus_net_webrtc::WebRtcTransport, String> {
    use platypus_engine_api::steam::steam_api as steam;
    let me = steam::user_id().parse::<u64>().unwrap_or(0);
    if me == 0 {
        return Err("WebRTC signalling needs Steam: Steam is not connected".into());
    }
    if steam::lobby_status() != "in" {
        return Err(
            "WebRTC signalling goes through the Steam lobby's chat: create or join a lobby first"
                .into(),
        );
    }
    let signaller = platypus_net_webrtc::LobbySignaller::new(SteamChat { me });
    platypus_net_webrtc::WebRtcTransport::new(signaller, config).map_err(|e| e.to_string())
}

/// The settings the host uses: STUN servers from `PLATYPUS_STUN` (comma separated URLs, `stun:host:port`), and loopback only
/// when `PLATYPUS_WEBRTC_LOOPBACK` is set (one machine, no firewall prompt).
#[cfg(feature = "webrtc")]
fn config() -> platypus_net_webrtc::WebRtcConfig {
    let mut c = if std::env::var_os("PLATYPUS_WEBRTC_LOOPBACK").is_some() {
        platypus_net_webrtc::WebRtcConfig::loopback()
    } else {
        platypus_net_webrtc::WebRtcConfig::default()
    };
    if let Ok(list) = std::env::var("PLATYPUS_STUN") {
        c.ice_servers = list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    c
}

#[cfg(feature = "webrtc")]
pub(crate) fn listen(max_players: usize) -> Result<Box<dyn Transport>, String> {
    listen_with(max_players, config())
}

#[cfg(feature = "webrtc")]
pub(crate) fn connect(remote: u64) -> Result<Box<dyn Transport>, String> {
    connect_with(remote, config())
}

#[cfg(feature = "webrtc")]
fn listen_with(
    max_players: usize,
    config: platypus_net_webrtc::WebRtcConfig,
) -> Result<Box<dyn Transport>, String> {
    let mut t = transport(config)?;
    t.listen(max_players);
    Ok(Box::new(t))
}

#[cfg(feature = "webrtc")]
fn connect_with(
    remote: u64,
    config: platypus_net_webrtc::WebRtcConfig,
) -> Result<Box<dyn Transport>, String> {
    let mut t = transport(config)?;
    t.connect(remote).map_err(|e| e.to_string())?;
    Ok(Box::new(t))
}

#[cfg(not(feature = "webrtc"))]
pub(crate) fn listen(_max_players: usize) -> Result<Box<dyn Transport>, String> {
    Err(NO_WEBRTC.to_string())
}

#[cfg(not(feature = "webrtc"))]
pub(crate) fn connect(_remote: u64) -> Result<Box<dyn Transport>, String> {
    Err(NO_WEBRTC.to_string())
}

#[cfg(not(feature = "webrtc"))]
const NO_WEBRTC: &str = "this build has no WebRTC support (the `webrtc` feature)";

#[cfg(test)]
mod tests {
    use super::*;

    // M8-RTC-19
    #[test]
    fn webrtc_addresses_are_told_apart_from_the_others_and_read() {
        assert_eq!(parse_address("127.0.0.1:7777"), None);
        assert_eq!(parse_address("steam:12"), None);
        assert_eq!(
            parse_address("webrtc:76561198057423572"),
            Some(Ok(76561198057423572))
        );
        for bad in ["webrtc:", "webrtc:abc", "webrtc:0", "webrtc:1:2"] {
            assert!(matches!(parse_address(bad), Some(Err(_))), "{bad}");
        }
    }

    // M8-RTC-20
    #[test]
    fn without_steam_or_a_lobby_a_webrtc_server_is_a_plain_error() {
        let e = match listen(4) {
            Err(e) => e,
            Ok(_) => panic!("expected an error"),
        };
        assert!(
            e.contains("Steam is not connected") || e.contains("no WebRTC support"),
            "{e}"
        );
    }

    // M8-RTC-21
    #[cfg(feature = "webrtc")]
    #[test]
    fn two_players_in_a_lobby_connect_over_webrtc_signalled_by_its_chat() {
        if !platypus_net::socket_tests(
            "two_players_in_a_lobby_connect_over_webrtc_signalled_by_its_chat",
        ) {
            return;
        }
        use platypus_engine_api::steam::steam_api as steam;
        use platypus_engine_api::steam_memory::{MemoryBackend, MemoryWorld};
        use platypus_net::{Channel, TransportEvent};
        use platypus_net_webrtc::WebRtcConfig;
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};

        const HOST: u64 = 76561198000000001;
        const GUEST: u64 = 76561198000000002;
        let world = MemoryWorld::new();
        let (lobby_tx, lobby_rx) = channel::<String>();

        // Each player is a thread of its own: the Steam backend and its events are per thread.
        let host_world = world.clone();
        let host = std::thread::spawn(move || {
            platypus_engine_api::steam::install(Some(Box::new(MemoryBackend::in_world(
                host_world, HOST, "Host",
            ))));
            steam::create_lobby("private", 4.0);
            platypus_engine_api::steam::pump();
            let lobby: serde_json::Value = serde_json::from_str(&steam::lobby()).unwrap();
            lobby_tx
                .send(lobby["id"].as_str().unwrap().to_string())
                .unwrap();
            let mut t = listen_with(4, WebRtcConfig::loopback()).unwrap();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                platypus_engine_api::steam::pump();
                for e in t.poll(start.elapsed()) {
                    if let TransportEvent::Data { peer, bytes, .. } = e {
                        let mut echo = b"echo ".to_vec();
                        echo.extend(bytes);
                        t.send(peer, Channel::Reliable, &echo).unwrap();
                        // Give the echo time to leave before the transport drops.
                        std::thread::sleep(Duration::from_millis(500));
                        return true;
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            false
        });

        platypus_engine_api::steam::install(Some(Box::new(MemoryBackend::in_world(
            world, GUEST, "Guest",
        ))));
        let lobby = lobby_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        steam::join_lobby(&lobby);
        platypus_engine_api::steam::pump();
        assert_eq!(steam::lobby_status(), "in");
        let mut t = connect_with(HOST, WebRtcConfig::loopback()).unwrap();
        let start = Instant::now();
        let mut got = false;
        while start.elapsed() < Duration::from_secs(15) && !got {
            platypus_engine_api::steam::pump();
            for e in t.poll(start.elapsed()) {
                match e {
                    TransportEvent::Connected(p) => {
                        t.send(p, Channel::Reliable, b"hi").unwrap();
                    }
                    TransportEvent::Data { bytes, .. } if bytes == b"echo hi" => got = true,
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(got, "no echo through WebRTC signalled by the lobby chat");
        assert!(
            host.join().unwrap(),
            "the host never saw the guest's message"
        );
        let _ = GUEST;
    }
}
