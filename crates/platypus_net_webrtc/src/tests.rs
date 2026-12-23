// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Two transports in one process, signalling through an in-memory hub, media over loopback UDP:
//! no network and no firewall prompt. Both are polled together, since polling is what moves
//! signalling.

use super::*;
use platypus_net::{ClientPhase, SERVER, Session, SessionConfig, SessionEvent};
use std::time::Instant;

const HOST: u64 = 100;
const GUEST: u64 = 200;

fn pair() -> (WebRtcTransport, WebRtcTransport, PeerId) {
    let hub = MemoryHub::new();
    let mut host = WebRtcTransport::new(hub.endpoint(HOST), WebRtcConfig::loopback()).unwrap();
    host.listen(4);
    let mut guest = WebRtcTransport::new(hub.endpoint(GUEST), WebRtcConfig::loopback()).unwrap();
    let peer = guest.connect(HOST).unwrap();
    (host, guest, peer)
}

/// Polls both until `done` says so (on the events of each so far) or ten seconds pass.
fn drive(
    a: &mut WebRtcTransport,
    b: &mut WebRtcTransport,
    mut done: impl FnMut(&[TransportEvent], &[TransportEvent]) -> bool,
) -> (Vec<TransportEvent>, Vec<TransportEvent>) {
    let start = Instant::now();
    let (mut ea, mut eb) = (Vec::new(), Vec::new());
    while start.elapsed() < Duration::from_secs(10) {
        ea.extend(a.poll(start.elapsed()));
        eb.extend(b.poll(start.elapsed()));
        if done(&ea, &eb) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    (ea, eb)
}

fn connected(e: &[TransportEvent]) -> Option<PeerId> {
    e.iter().find_map(|e| match e {
        TransportEvent::Connected(p) => Some(*p),
        _ => None,
    })
}

fn data_count(e: &[TransportEvent]) -> usize {
    e.iter()
        .filter(|e| matches!(e, TransportEvent::Data { .. }))
        .count()
}

/// A connected pair: (host, guest, host's peer for the guest, guest's peer for the host).
fn up() -> (WebRtcTransport, WebRtcTransport, PeerId, PeerId) {
    let (mut host, mut guest, g_peer) = pair();
    let (h, g) = drive(&mut host, &mut guest, |h, g| {
        connected(h).is_some() && connected(g).is_some()
    });
    let h_peer = connected(&h).expect("the host saw the guest");
    assert_eq!(connected(&g), Some(g_peer));
    (host, guest, h_peer, g_peer)
}

// M8-RTC-12
#[test]
fn every_channel_carries_data_both_ways_over_real_webrtc() {
    if !platypus_net::socket_tests("every_channel_carries_data_both_ways_over_real_webrtc") {
        return;
    }
    let (mut host, mut guest, h_peer, g_peer) = up();
    for (i, ch) in Channel::ALL.into_iter().enumerate() {
        guest
            .send(g_peer, ch, format!("up {i}").as_bytes())
            .unwrap();
        host.send(h_peer, ch, format!("down {i}").as_bytes())
            .unwrap();
    }
    let (got_host, got_guest) = drive(&mut host, &mut guest, |h, g| {
        data_count(h) >= 4 && data_count(g) >= 4
    });
    for (got, prefix) in [(got_host, "up"), (got_guest, "down")] {
        for (i, ch) in Channel::ALL.into_iter().enumerate() {
            let want = format!("{prefix} {i}").into_bytes();
            assert!(
                got.iter().any(|e| matches!(e, TransportEvent::Data { channel, bytes, .. } if *channel == ch && *bytes == want)),
                "{prefix} on {ch:?} missing from {got:?}"
            );
        }
    }
    assert_eq!(host.peers(), vec![h_peer]);
}

// M8-RTC-13
#[test]
fn reliable_messages_keep_their_order_and_the_size_limit_is_enforced() {
    if !platypus_net::socket_tests(
        "reliable_messages_keep_their_order_and_the_size_limit_is_enforced",
    ) {
        return;
    }
    let (mut host, mut guest, h_peer, g_peer) = up();
    for i in 0..200u32 {
        guest
            .send(g_peer, Channel::Reliable, &i.to_le_bytes())
            .unwrap();
    }
    let big = vec![7u8; 12_000];
    guest.send(g_peer, Channel::Reliable, &big).unwrap();
    let (got, _) = drive(&mut host, &mut guest, |h, _| data_count(h) >= 201);
    let msgs: Vec<&Vec<u8>> = got
        .iter()
        .filter_map(|e| match e {
            TransportEvent::Data { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(msgs.len(), 201);
    for (i, m) in msgs.iter().take(200).enumerate() {
        assert_eq!(**m, (i as u32).to_le_bytes().to_vec(), "message {i}");
    }
    assert_eq!(*msgs[200], big);
    let too_big = vec![0u8; MAX_MESSAGE + 1];
    assert!(matches!(
        guest.send(g_peer, Channel::Reliable, &too_big),
        Err(NetError::TooLarge { .. })
    ));
    assert!(matches!(
        host.send(h_peer + 99, Channel::Reliable, b"x"),
        Err(NetError::UnknownPeer(_))
    ));
}

// M8-RTC-14
#[test]
fn a_disconnect_reaches_the_other_side_with_the_reliable_goodbye_first() {
    if !platypus_net::socket_tests(
        "a_disconnect_reaches_the_other_side_with_the_reliable_goodbye_first",
    ) {
        return;
    }
    let (mut host, mut guest, h_peer, g_peer) = up();
    guest
        .send(g_peer, Channel::Reliable, b"last words")
        .unwrap();
    guest.disconnect(g_peer);
    let (got_host, got_guest) = drive(&mut host, &mut guest, |h, g| {
        h.iter()
            .any(|e| matches!(e, TransportEvent::Disconnected(..)))
            && g.iter()
                .any(|e| matches!(e, TransportEvent::Disconnected(..)))
    });
    let data = got_host
        .iter()
        .position(|e| matches!(e, TransportEvent::Data { bytes, .. } if bytes == b"last words"));
    let end = got_host
        .iter()
        .position(|e| matches!(e, TransportEvent::Disconnected(..)));
    assert!(data.is_some(), "{got_host:?}");
    assert!(data < end);
    assert!(matches!(
        got_host[end.unwrap()],
        TransportEvent::Disconnected(p, DisconnectReason::Remote) if p == h_peer
    ));
    assert!(got_guest.contains(&TransportEvent::Disconnected(
        g_peer,
        DisconnectReason::Local
    )));
    assert!(host.peers().is_empty() && guest.peers().is_empty());
}

// M8-RTC-15
#[test]
fn offers_to_a_transport_that_is_not_listening_or_is_full_are_ignored() {
    if !platypus_net::socket_tests(
        "offers_to_a_transport_that_is_not_listening_or_is_full_are_ignored",
    ) {
        return;
    }
    let hub = MemoryHub::new();
    let mut deaf = WebRtcTransport::new(hub.endpoint(HOST), WebRtcConfig::loopback()).unwrap();
    let mut guest = WebRtcTransport::new(hub.endpoint(GUEST), WebRtcConfig::loopback()).unwrap();
    guest.connect(HOST).unwrap();
    // Not listening: the offer is dropped, so nothing connects (two seconds is ample on loopback,
    // where a real connection takes a few hundred milliseconds).
    let t = Instant::now();
    let (h, g) = drive(&mut deaf, &mut guest, |_, _| {
        t.elapsed() > Duration::from_secs(2)
    });
    assert!(h.is_empty() && g.is_empty(), "{h:?} {g:?}");

    // Listening with room for one: the first guest gets in, the second is ignored.
    let hub = MemoryHub::new();
    let mut host = WebRtcTransport::new(hub.endpoint(HOST), WebRtcConfig::loopback()).unwrap();
    host.listen(1);
    let mut first = WebRtcTransport::new(hub.endpoint(GUEST), WebRtcConfig::loopback()).unwrap();
    let mut second =
        WebRtcTransport::new(hub.endpoint(GUEST + 1), WebRtcConfig::loopback()).unwrap();
    first.connect(HOST).unwrap();
    drive(&mut host, &mut first, |h, g| {
        connected(h).is_some() && connected(g).is_some()
    });
    second.connect(HOST).unwrap();
    let t = Instant::now();
    let (h, _) = drive(&mut host, &mut second, |_, _| {
        t.elapsed() > Duration::from_secs(2)
    });
    assert!(connected(&h).is_none(), "{h:?}");
    assert_eq!(host.peers().len(), 1);
}

// M8-RTC-16
#[test]
fn a_session_handshakes_and_exchanges_messages_over_webrtc() {
    if !platypus_net::socket_tests("a_session_handshakes_and_exchanges_messages_over_webrtc") {
        return;
    }
    let hub = MemoryHub::new();
    let cfg = SessionConfig {
        schema_hash: 5,
        game_version: "t".into(),
        ..SessionConfig::default()
    };
    let mut host_t = WebRtcTransport::new(hub.endpoint(HOST), WebRtcConfig::loopback()).unwrap();
    host_t.listen(4);
    let mut server = Session::server(host_t, cfg.clone());
    let mut guest_t = WebRtcTransport::new(hub.endpoint(GUEST), WebRtcConfig::loopback()).unwrap();
    guest_t.connect(HOST).unwrap();
    let mut client = Session::client(guest_t, cfg, "rtc", None);

    let start = Instant::now();
    let (mut joined, mut connected, mut got_up, mut got_down) = (false, false, false, false);
    while start.elapsed() < Duration::from_secs(10) && !(got_up && got_down) {
        let now = start.elapsed();
        for e in server.update(now) {
            match e {
                SessionEvent::PlayerJoined { player, .. } => {
                    joined = true;
                    server
                        .send(player, Channel::Reliable, b"hello player")
                        .unwrap();
                }
                SessionEvent::Message { bytes, .. } if bytes == b"hello server" => got_up = true,
                _ => {}
            }
        }
        for e in client.update(now) {
            match e {
                SessionEvent::Connected { .. } => {
                    connected = true;
                    client
                        .send(SERVER, Channel::Reliable, b"hello server")
                        .unwrap();
                }
                SessionEvent::Message { bytes, .. } if bytes == b"hello player" => got_down = true,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(joined && connected && got_up && got_down);
    assert_eq!(client.phase(), Some(ClientPhase::Connected));
}

// M8-RTC-17
#[test]
fn dropping_a_transport_with_peers_connected_is_prompt_and_the_other_side_notices() {
    if !platypus_net::socket_tests(
        "dropping_a_transport_with_peers_connected_is_prompt_and_the_other_side_notices",
    ) {
        return;
    }
    let (mut host, guest, _h_peer, _g_peer) = up();
    let start = Instant::now();
    drop(guest);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    let mut none =
        WebRtcTransport::new(MemoryHub::new().endpoint(1), WebRtcConfig::loopback()).unwrap();
    let (h, _) = drive(&mut host, &mut none, |h, _| {
        h.iter()
            .any(|e| matches!(e, TransportEvent::Disconnected(..)))
    });
    assert!(
        h.iter()
            .any(|e| matches!(e, TransportEvent::Disconnected(_, DisconnectReason::Remote))),
        "{h:?}"
    );
}
