// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A `platypus_net` [`Transport`] over Steam's networking sockets: peers are Steam ids, Steam relays
//! the traffic when a direct path is not possible, so no port forwarding and no address to share.
//! A server `listen`s on a virtual port, a client `connect`s to the server's Steam id (the lobby
//! owner's, when the lobby is how players find each other).
//!
//! Steam's messages carry no channel, so each message starts with a tag byte, as the QUIC
//! transport's datagrams do:
//!
//! | Channel | Frame | Sent as |
//! |---|---|---|
//! | `Unreliable` | `[0] payload` | unreliable |
//! | `UnreliableSequenced` | `[1] seq:u32 payload`, an older one than already delivered is dropped | unreliable |
//! | `Reliable` | `[2] payload` | reliable (ordered) |
//! | `ReliableUnordered` | `[3] payload` | reliable (Steam has no unordered kind: ordered is stronger) |
//!
//! A message is at most [`MAX_MESSAGE`] bytes (Steam's limit is 512 KiB; QUIC's 16 MiB is not
//! available here). The transport is polled from the game thread only: it holds the Steam hub, which
//! belongs to that thread, so it asserts the thread instead of being `Send` by nature.

use crate::sockets::{
    Conn, Listen, PollGroup, RealWire, STATE_CLOSED_BY_PEER, STATE_CONNECTED, STATE_CONNECTING,
    STATE_PROBLEM_LOCALLY, Status, Wire,
};
use platypus_net::{Channel, DisconnectReason, NetError, PeerId, Time, Transport, TransportEvent};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::thread::ThreadId;

/// The frame header of the sequenced channel (and the room every unreliable payload leaves).
const HEADER: usize = 5;
/// Steam's largest message is 512 KiB; the frame header comes out of it.
pub const MAX_MESSAGE: usize = 512 * 1024 - HEADER;
const MTU: usize = 1200;
/// `ESteamNetworkingConnectionState_Dead`: Steam is done with a connection we closed.
const STATE_DEAD: i32 = -3;

/// Builds the frame for `data` on `channel` (`seq` is the sequenced channel's counter).
pub fn frame(channel: Channel, seq: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + HEADER);
    match channel {
        Channel::Unreliable => out.push(0),
        Channel::UnreliableSequenced => {
            out.push(1);
            out.extend_from_slice(&seq.to_le_bytes());
        }
        Channel::Reliable => out.push(2),
        Channel::ReliableUnordered => out.push(3),
    }
    out.extend_from_slice(data);
    out
}

/// Splits a frame into its channel, its sequence number (sequenced only) and its payload;
/// `None` for a frame that is empty or malformed.
pub fn unframe(bytes: &[u8]) -> Option<(Channel, Option<u32>, &[u8])> {
    match *bytes.first()? {
        0 => Some((Channel::Unreliable, None, &bytes[1..])),
        1 if bytes.len() >= HEADER => {
            let seq = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
            Some((Channel::UnreliableSequenced, Some(seq), &bytes[HEADER..]))
        }
        2 => Some((Channel::Reliable, None, &bytes[1..])),
        3 => Some((Channel::ReliableUnordered, None, &bytes[1..])),
        _ => None,
    }
}

struct Peer {
    conn: Conn,
    /// Steam said `Connected` (and the host was told).
    up: bool,
    /// The Steam id on the other end, 0 until known.
    remote: u64,
    seq_out: u32,
    seq_in: Option<u32>,
}

pub struct SteamTransport {
    wire: Box<dyn Wire>,
    owner: ThreadId,
    listen: Option<Listen>,
    /// The peer this transport connected out to (a client), if any.
    client_peer: Option<PeerId>,
    group: PollGroup,
    peers: BTreeMap<PeerId, Peer>,
    by_conn: HashMap<Conn, PeerId>,
    /// Connections this side closed, until Steam says it is done with them.
    closing: HashSet<Conn>,
    next_peer: PeerId,
    events: VecDeque<TransportEvent>,
}

// SAFETY: the transport holds Steam's per-thread callback hub, so it must stay on the thread it was
// made on; every entry point asserts that. The `Send` bound of `Transport` is only there because the
// network host is stored behind a trait object.
unsafe impl Send for SteamTransport {}

impl SteamTransport {
    fn new(wire: Box<dyn Wire>, listen: Option<Listen>) -> SteamTransport {
        let group = wire.create_poll_group();
        SteamTransport {
            wire,
            owner: std::thread::current().id(),
            listen,
            client_peer: None,
            group,
            peers: BTreeMap::new(),
            by_conn: HashMap::new(),
            closing: HashSet::new(),
            next_peer: 1,
            events: VecDeque::new(),
        }
    }

    /// A server: clients connect to this player's Steam id and `virtual_port`.
    pub fn listen(wire: Box<dyn Wire>, virtual_port: i32) -> Result<SteamTransport, String> {
        let listen = wire.listen(virtual_port)?;
        Ok(SteamTransport::new(wire, Some(listen)))
    }

    /// A client of the server at `remote` (a Steam id) and `virtual_port`. Returns the transport and
    /// the peer id of the server; `Connected` follows when Steam has found a path.
    pub fn connect(
        wire: Box<dyn Wire>,
        remote: u64,
        virtual_port: i32,
    ) -> Result<(SteamTransport, PeerId), String> {
        let conn = wire.connect(remote, virtual_port)?;
        let mut t = SteamTransport::new(wire, None);
        let peer = t.add_peer(conn, remote);
        t.client_peer = Some(peer);
        Ok((t, peer))
    }

    /// A server on the real Steam connection of this thread.
    pub fn listen_steam(virtual_port: i32) -> Result<SteamTransport, String> {
        Self::listen(real_wire()?, virtual_port)
    }

    /// A client over the real Steam connection of this thread.
    pub fn connect_steam(
        remote: u64,
        virtual_port: i32,
    ) -> Result<(SteamTransport, PeerId), String> {
        Self::connect(real_wire()?, remote, virtual_port)
    }

    /// The Steam id of a connected peer (a server can check it against the lobby's members).
    pub fn steam_id(&self, peer: PeerId) -> Option<u64> {
        self.peers
            .get(&peer)
            .map(|p| p.remote)
            .filter(|id| *id != 0)
    }

    fn check_thread(&self) {
        assert_eq!(
            self.owner,
            std::thread::current().id(),
            "a SteamTransport belongs to the thread that made it"
        );
    }

    fn add_peer(&mut self, conn: Conn, remote: u64) -> PeerId {
        let peer = self.next_peer;
        self.next_peer += 1;
        self.wire.set_poll_group(conn, self.group);
        self.by_conn.insert(conn, peer);
        self.peers.insert(
            peer,
            Peer {
                conn,
                up: false,
                remote,
                seq_out: 0,
                seq_in: None,
            },
        );
        peer
    }

    /// Forgets a peer and tells Steam the connection is finished.
    fn drop_peer(&mut self, peer: PeerId, debug: &str, linger: bool) {
        if let Some(p) = self.peers.remove(&peer) {
            self.by_conn.remove(&p.conn);
            self.closing.insert(p.conn);
            self.wire.close(p.conn, debug, linger);
        }
    }

    fn on_status(&mut self, s: Status) {
        // A connection this side closed: only wait for Steam to be done with it.
        if self.closing.contains(&s.conn) {
            if s.state == STATE_DEAD {
                self.closing.remove(&s.conn);
            }
            return;
        }
        match s.state {
            STATE_CONNECTING
                if self.listen == Some(s.listen) && !self.by_conn.contains_key(&s.conn) =>
            {
                if self.wire.accept(s.conn) {
                    let remote = self.wire.remote_steam_id(&s.identity);
                    self.add_peer(s.conn, remote);
                } else {
                    self.closing.insert(s.conn);
                    self.wire.close(s.conn, "could not accept", false);
                }
            }
            STATE_CONNECTED => {
                if let Some(peer) = self.by_conn.get(&s.conn).copied()
                    && let Some(p) = self.peers.get_mut(&peer)
                    && !p.up
                {
                    p.up = true;
                    if p.remote == 0 {
                        p.remote = self.wire.remote_steam_id(&s.identity);
                    }
                    self.events.push_back(TransportEvent::Connected(peer));
                }
            }
            STATE_CLOSED_BY_PEER | STATE_PROBLEM_LOCALLY => {
                let Some(peer) = self.by_conn.get(&s.conn).copied() else {
                    return;
                };
                let up = self.peers.get(&peer).is_some_and(|p| p.up);
                let reason = if s.state == STATE_CLOSED_BY_PEER {
                    DisconnectReason::Remote
                } else {
                    DisconnectReason::Error(if s.debug.is_empty() {
                        format!("Steam connection problem {}", s.end_reason)
                    } else {
                        s.debug.clone()
                    })
                };
                // A connection that never came up is the host's news only when it was the host's own
                // attempt (a client): a server's half-open one was never announced.
                if up || self.client_peer == Some(peer) {
                    let reason = if up || s.state != STATE_CLOSED_BY_PEER {
                        reason
                    } else {
                        DisconnectReason::Error(if s.debug.is_empty() {
                            "the server closed the connection before it came up".to_string()
                        } else {
                            s.debug.clone()
                        })
                    };
                    self.events
                        .push_back(TransportEvent::Disconnected(peer, reason));
                }
                self.drop_peer(peer, "closed", false);
            }
            _ => {}
        }
    }

    fn on_message(&mut self, conn: Conn, bytes: &[u8]) {
        let Some(peer) = self.by_conn.get(&conn).copied() else {
            return;
        };
        let Some((channel, seq, payload)) = unframe(bytes) else {
            return;
        };
        if let Some(seq) = seq {
            let p = self.peers.get_mut(&peer).expect("a known connection");
            // Newer than the newest seen, allowing the counter to wrap.
            let newer = p
                .seq_in
                .is_none_or(|last| seq.wrapping_sub(last) as i32 > 0);
            if !newer {
                return;
            }
            p.seq_in = Some(seq);
        }
        self.events.push_back(TransportEvent::Data {
            peer,
            channel,
            bytes: payload.to_vec(),
        });
    }
}

fn real_wire() -> Result<Box<dyn Wire>, String> {
    let hub = crate::hub::current().ok_or("Steam is not connected")?;
    Ok(Box::new(RealWire::new(hub)?))
}

impl Transport for SteamTransport {
    fn send(&mut self, peer: PeerId, channel: Channel, data: &[u8]) -> Result<(), NetError> {
        self.check_thread();
        let unreliable = matches!(channel, Channel::Unreliable | Channel::UnreliableSequenced);
        if unreliable && data.len() + HEADER > self.max_unreliable() {
            return Err(NetError::TooLarge {
                len: data.len(),
                max: self.max_unreliable() - HEADER,
            });
        }
        if data.len() > MAX_MESSAGE {
            return Err(NetError::TooLarge {
                len: data.len(),
                max: MAX_MESSAGE,
            });
        }
        let p = self
            .peers
            .get_mut(&peer)
            .ok_or(NetError::UnknownPeer(peer))?;
        let seq = if channel == Channel::UnreliableSequenced {
            p.seq_out = p.seq_out.wrapping_add(1);
            p.seq_out
        } else {
            0
        };
        let framed = frame(channel, seq, data);
        self.wire
            .send(p.conn, &framed, !unreliable)
            .map_err(|code| NetError::Other(format!("Steam would not send: result {code}")))
    }

    fn poll(&mut self, _now: Time) -> Vec<TransportEvent> {
        self.check_thread();
        self.wire.pump();
        let listen = self.listen;
        let known: HashSet<Conn> = self.by_conn.keys().copied().collect();
        let closing = self.closing.clone();
        let statuses = self.wire.take_status(&mut |s| {
            known.contains(&s.conn)
                || closing.contains(&s.conn)
                || (s.listen != 0 && listen == Some(s.listen))
        });
        // Connections coming up first, then the messages, then the ones going away: a message sent
        // just before a close reaches us in the same batch as the close, and must be delivered
        // before the host hears the peer is gone (and after it heard the peer came up).
        let (ends, rest): (Vec<_>, Vec<_>) = statuses
            .into_iter()
            .partition(|s| matches!(s.state, STATE_CLOSED_BY_PEER | STATE_PROBLEM_LOCALLY));
        for s in rest {
            self.on_status(s);
        }
        for (conn, bytes) in self.wire.receive(self.group) {
            self.on_message(conn, &bytes);
        }
        for s in ends {
            self.on_status(s);
        }
        self.events.drain(..).collect()
    }

    fn disconnect(&mut self, peer: PeerId) {
        self.check_thread();
        if self.peers.contains_key(&peer) {
            // Linger: what was sent just before reaches the other side first.
            self.drop_peer(peer, "closed", true);
            self.events
                .push_back(TransportEvent::Disconnected(peer, DisconnectReason::Local));
        }
    }

    fn peers(&self) -> Vec<PeerId> {
        self.peers
            .iter()
            .filter(|(_, p)| p.up)
            .map(|(id, _)| *id)
            .collect()
    }

    fn max_unreliable(&self) -> usize {
        MTU
    }
}

impl Drop for SteamTransport {
    fn drop(&mut self) {
        if self.owner != std::thread::current().id() {
            // Not the Steam thread: leave it to Steam's own clean-up rather than touch its state.
            return;
        }
        let peers: Vec<PeerId> = self.peers.keys().copied().collect();
        for peer in peers {
            self.drop_peer(peer, "closed", true);
        }
        if let Some(l) = self.listen.take() {
            self.wire.close_listen(l);
        }
        self.wire.destroy_poll_group(self.group);
    }
}

#[cfg(test)]
impl SteamTransport {
    /// The Steam connection handle of a peer (tests break it).
    fn peers_conn(&self, peer: PeerId) -> Conn {
        self.peers[&peer].conn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_wire::FakeNet;
    use platypus_net::{ClientPhase, SERVER, Session, SessionConfig, SessionEvent};
    use std::time::Duration;

    const HOST: u64 = 76561190000000001;
    const GUEST: u64 = 76561190000000002;
    const GUEST2: u64 = 76561190000000003;
    const PORT: i32 = 7;

    fn server(net: &FakeNet) -> SteamTransport {
        SteamTransport::listen(net.wire(HOST), PORT).unwrap()
    }

    fn client(net: &FakeNet, who: u64) -> (SteamTransport, PeerId) {
        SteamTransport::connect(net.wire(who), HOST, PORT).unwrap()
    }

    /// Polls each transport a few times (each poll moves the fake network one step).
    fn run(ts: &mut [&mut SteamTransport]) -> Vec<Vec<TransportEvent>> {
        let mut out = vec![Vec::new(); ts.len()];
        for i in 0..6 {
            for (n, t) in ts.iter_mut().enumerate() {
                out[n].extend(t.poll(Duration::from_millis(i)));
            }
        }
        out
    }

    /// A server and a client that are connected, with the connection events already taken.
    fn up() -> (FakeNet, SteamTransport, SteamTransport, PeerId) {
        let net = FakeNet::default();
        let mut s = server(&net);
        let (mut c, cp) = client(&net, GUEST);
        run(&mut [&mut s, &mut c]);
        (net, s, c, cp)
    }

    fn data(events: &[TransportEvent], channel: Channel) -> Vec<Vec<u8>> {
        events
            .iter()
            .filter_map(|e| match e {
                TransportEvent::Data {
                    channel: c, bytes, ..
                } if *c == channel => Some(bytes.clone()),
                _ => None,
            })
            .collect()
    }

    // M8-STM-28
    #[test]
    fn frames_carry_their_channel_and_the_sequence_number() {
        for channel in Channel::ALL {
            let f = frame(channel, 9, b"payload");
            let (c, seq, payload) = unframe(&f).unwrap();
            assert_eq!((c, payload), (channel, &b"payload"[..]));
            assert_eq!(seq.is_some(), channel == Channel::UnreliableSequenced);
            if let Some(seq) = seq {
                assert_eq!(seq, 9);
            }
        }
        assert_eq!(frame(Channel::Unreliable, 0, b"").len(), 1);
        assert_eq!(frame(Channel::UnreliableSequenced, 0, b"").len(), HEADER);
        assert!(unframe(&[]).is_none(), "empty");
        assert!(unframe(&[9, 1, 2]).is_none(), "an unknown tag");
        assert!(
            unframe(&[1, 0, 0]).is_none(),
            "a sequenced frame without its number"
        );
    }

    // M8-STM-29
    #[test]
    fn a_client_connects_to_a_listening_server_and_both_sides_hear_connected() {
        let net = FakeNet::default();
        let mut s = server(&net);
        let (mut c, cp) = client(&net, GUEST);
        assert!(c.peers().is_empty(), "not up yet");
        let events = run(&mut [&mut s, &mut c]);
        let server_peer = match events[0][..] {
            [TransportEvent::Connected(p)] => p,
            ref other => panic!("{other:?}"),
        };
        assert_eq!(events[1], vec![TransportEvent::Connected(cp)]);
        assert_eq!(s.peers(), vec![server_peer]);
        assert_eq!(c.peers(), vec![cp]);
        assert_eq!(
            s.steam_id(server_peer),
            Some(GUEST),
            "the server knows who connected"
        );
        assert_eq!(c.steam_id(cp), Some(HOST));
    }

    // M8-STM-30
    #[test]
    fn every_channel_carries_data_both_ways_and_reliable_messages_keep_their_order() {
        let (_net, mut s, mut c, cp) = up();
        let sp = s.peers()[0];
        for ch in Channel::ALL {
            c.send(cp, ch, format!("up {ch:?}").as_bytes()).unwrap();
            s.send(sp, ch, format!("down {ch:?}").as_bytes()).unwrap();
        }
        for i in 0..50u32 {
            c.send(cp, Channel::Reliable, &i.to_le_bytes()).unwrap();
        }
        let got = run(&mut [&mut s, &mut c]);
        for ch in Channel::ALL {
            assert!(
                data(&got[0], ch).contains(&format!("up {ch:?}").into_bytes()),
                "server got {ch:?}"
            );
            assert_eq!(data(&got[1], ch), vec![format!("down {ch:?}").into_bytes()]);
        }
        let ordered: Vec<u32> = data(&got[0], Channel::Reliable)
            .iter()
            .filter(|b| b.len() == 4)
            .map(|b| u32::from_le_bytes(b[..4].try_into().unwrap()))
            .collect();
        assert_eq!(ordered, (0..50).collect::<Vec<_>>());
    }

    // M8-STM-31
    #[test]
    fn a_sequenced_message_older_than_one_already_delivered_is_dropped() {
        let (_net, mut s, c, _) = up();
        drop(c);
        let sp = *s.peers.keys().next().expect("a peer");
        let conn = s.peers[&sp].conn;
        for seq in [5u32, 3, 6, 6, u32::MAX, 1] {
            s.on_message(
                conn,
                &frame(Channel::UnreliableSequenced, seq, &seq.to_le_bytes()),
            );
        }
        let seen: Vec<u32> = data(
            &s.events.drain(..).collect::<Vec<_>>(),
            Channel::UnreliableSequenced,
        )
        .iter()
        .map(|b| u32::from_le_bytes(b[..4].try_into().unwrap()))
        .collect();
        // 5 first; 3 and the repeated 6 are not newer; MAX is far ahead of 6 as the counter wraps
        // (a jump of more than half the range counts as older), and 1 is older than 6.
        assert_eq!(seen, vec![5, 6]);
    }

    // M8-STM-32
    #[test]
    fn a_message_to_nobody_or_too_large_is_an_error_not_a_hang() {
        let (_net, mut s, mut c, cp) = up();
        assert_eq!(
            s.send(99, Channel::Reliable, b"x"),
            Err(NetError::UnknownPeer(99))
        );
        let big = vec![0u8; MTU];
        assert!(matches!(
            c.send(cp, Channel::Unreliable, &big),
            Err(NetError::TooLarge { .. })
        ));
        assert!(matches!(
            c.send(cp, Channel::UnreliableSequenced, &big),
            Err(NetError::TooLarge { .. })
        ));
        let huge = vec![0u8; MAX_MESSAGE + 1];
        assert!(matches!(
            c.send(cp, Channel::Reliable, &huge),
            Err(NetError::TooLarge { max, .. }) if max == MAX_MESSAGE
        ));
        // Right at the limit goes through.
        assert!(
            c.send(cp, Channel::Reliable, &vec![0u8; MAX_MESSAGE])
                .is_ok()
        );
    }

    // M8-STM-33
    #[test]
    fn a_disconnect_tells_the_other_side_after_the_goodbye_arrives() {
        let (_net, mut s, mut c, cp) = up();
        c.send(cp, Channel::Reliable, b"last words").unwrap();
        c.disconnect(cp);
        let got = run(&mut [&mut s, &mut c]);
        // The closing side hears Disconnected(Local) on its next poll, and has no peers left.
        assert_eq!(
            got[1],
            vec![TransportEvent::Disconnected(cp, DisconnectReason::Local)]
        );
        assert!(c.peers().is_empty());
        // The other side gets the goodbye first, then hears the peer is gone.
        let sp = 1;
        assert_eq!(
            got[0],
            vec![
                TransportEvent::Data {
                    peer: sp,
                    channel: Channel::Reliable,
                    bytes: b"last words".to_vec()
                },
                TransportEvent::Disconnected(sp, DisconnectReason::Remote),
            ]
        );
        assert!(s.peers().is_empty());
        // Sending to the gone peer is an error.
        assert_eq!(
            s.send(sp, Channel::Reliable, b"x"),
            Err(NetError::UnknownPeer(sp))
        );
    }

    // M8-STM-34
    #[test]
    fn connecting_to_a_server_that_is_not_listening_is_a_disconnect_with_a_reason() {
        let net = FakeNet::default();
        let (mut c, cp) = client(&net, GUEST);
        let got = run(&mut [&mut c]);
        match &got[0][..] {
            [TransportEvent::Disconnected(p, DisconnectReason::Error(why))] => {
                assert_eq!(*p, cp);
                assert_eq!(why, "no one is listening there");
            }
            other => panic!("{other:?}"),
        }
        assert!(c.peers().is_empty());
    }

    // M8-STM-35
    #[test]
    fn two_clients_get_their_own_peers_and_their_own_messages() {
        let net = FakeNet::default();
        let mut s = server(&net);
        let (mut a, ap) = client(&net, GUEST);
        let (mut b, bp) = client(&net, GUEST2);
        let up = run(&mut [&mut s, &mut a, &mut b]);
        let peers: Vec<PeerId> = up[0]
            .iter()
            .filter_map(|e| match e {
                TransportEvent::Connected(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(peers.len(), 2);
        assert_ne!(peers[0], peers[1]);
        assert_eq!(up[1], vec![TransportEvent::Connected(ap)]);
        assert_eq!(up[2], vec![TransportEvent::Connected(bp)]);
        let ids: Vec<u64> = peers.iter().map(|p| s.steam_id(*p).unwrap()).collect();
        assert!(ids.contains(&GUEST) && ids.contains(&GUEST2));

        // Each client's message arrives from its own peer, and the server's reply to one reaches only it.
        a.send(ap, Channel::Reliable, b"from a").unwrap();
        b.send(bp, Channel::Reliable, b"from b").unwrap();
        let from_a = peers
            .iter()
            .find(|p| s.steam_id(**p) == Some(GUEST))
            .copied()
            .unwrap();
        s.send(from_a, Channel::Reliable, b"to a").unwrap();
        let got = run(&mut [&mut s, &mut a, &mut b]);
        let by_peer = |p: PeerId| -> Vec<Vec<u8>> {
            got[0]
                .iter()
                .filter_map(|e| match e {
                    TransportEvent::Data { peer, bytes, .. } if *peer == p => Some(bytes.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(by_peer(from_a), vec![b"from a".to_vec()]);
        assert_eq!(data(&got[1], Channel::Reliable), vec![b"to a".to_vec()]);
        assert!(data(&got[2], Channel::Reliable).is_empty());
    }

    // M8-STM-36
    #[test]
    fn dropping_a_transport_closes_its_connections_and_its_listen_socket() {
        let (net, s, mut c, cp) = up();
        assert_eq!(net.open(), (2, 1));
        drop(s);
        let got = run(&mut [&mut c]);
        assert_eq!(
            got[0],
            vec![TransportEvent::Disconnected(cp, DisconnectReason::Remote)]
        );
        drop(c);
        assert_eq!(net.open(), (0, 0), "no connection or listen socket is left");
        // The server's close lingered so what it sent just before is not cut off.
        assert!(net.closes().iter().any(|(_, linger)| *linger));
    }

    // M8-STM-37
    #[test]
    fn a_server_that_cannot_accept_closes_the_connection_and_the_client_hears_why() {
        let net = FakeNet::default();
        net.set_refuse_accept(true);
        let mut s = server(&net);
        let (mut c, cp) = client(&net, GUEST);
        let got = run(&mut [&mut s, &mut c]);
        assert!(
            got[0].is_empty(),
            "the server never announced a half-open peer"
        );
        assert!(s.peers().is_empty());
        match &got[1][..] {
            [TransportEvent::Disconnected(p, DisconnectReason::Error(_))] => assert_eq!(*p, cp),
            other => panic!("{other:?}"),
        }
    }

    // M8-STM-38
    #[test]
    fn reliable_channels_are_sent_reliably_and_the_others_may_be_lost() {
        let (net, mut s, mut c, cp) = up();
        net.set_drop_unreliable(true);
        for ch in Channel::ALL {
            c.send(cp, ch, &[ch as u8]).unwrap();
        }
        let got = run(&mut [&mut s, &mut c]);
        assert!(data(&got[0], Channel::Unreliable).is_empty());
        assert!(data(&got[0], Channel::UnreliableSequenced).is_empty());
        assert_eq!(data(&got[0], Channel::Reliable).len(), 1);
        assert_eq!(data(&got[0], Channel::ReliableUnordered).len(), 1);
        assert_eq!(
            net.unreliable_sent(),
            2,
            "the two unreliable channels went the unreliable way"
        );
    }

    // M8-STM-39
    #[test]
    fn a_problem_with_the_path_ends_the_connection_with_steams_reason() {
        let (net, mut s, mut c, cp) = up();
        let conn = c.peers_conn(cp);
        net.break_connection(conn, "relay lost");
        let got = run(&mut [&mut s, &mut c]);
        assert_eq!(
            got[1],
            vec![TransportEvent::Disconnected(
                cp,
                DisconnectReason::Error("relay lost".into())
            )]
        );
        assert!(c.peers().is_empty());
    }

    /// Polls both transports for up to `ms` milliseconds, or until `done` says so.
    fn poll_real(
        a: &mut SteamTransport,
        b: &mut SteamTransport,
        ms: u64,
        mut done: impl FnMut(&[TransportEvent], &[TransportEvent]) -> bool,
    ) -> (Vec<TransportEvent>, Vec<TransportEvent>) {
        let start = std::time::Instant::now();
        let (mut ea, mut eb) = (Vec::new(), Vec::new());
        while start.elapsed() < Duration::from_millis(ms) {
            ea.extend(a.poll(start.elapsed()));
            eb.extend(b.poll(start.elapsed()));
            if done(&ea, &eb) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (ea, eb)
    }

    // M8-STM-41: against the real Steam client, a transport listening on this player's Steam id and a
    // second one connecting to it (a peer-to-peer connection to yourself, which Steam may refuse; the
    // test prints what it did). Needs the Steam client, its library on the path and
    // `PLATYPUS_STEAM_APP_ID` (a test app such as Valve's 480).
    #[test]
    #[ignore = "needs the Steam client, its library and PLATYPUS_STEAM_APP_ID"]
    fn on_the_real_steam_a_player_can_connect_to_their_own_listener() {
        let Some(app) = std::env::var("PLATYPUS_STEAM_APP_ID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            return;
        };
        let steam = crate::connect(app, &[]).expect("Steam is running and its library is found");
        let me = platypus_engine_api::steam::Backend::user_id(&steam);
        let mut srv = SteamTransport::listen_steam(11).expect("a listen socket");
        let (mut cli, cp) = SteamTransport::connect_steam(me, 11).expect("a connection");
        let (es, ec) = poll_real(&mut srv, &mut cli, 20_000, |s, c| {
            s.iter().any(|e| matches!(e, TransportEvent::Connected(_)))
                && c.iter().any(|e| matches!(e, TransportEvent::Connected(_)))
        });
        println!("server events: {es:?}\nclient events: {ec:?}");
        assert!(
            ec.contains(&TransportEvent::Connected(cp)),
            "the client came up: {ec:?}"
        );
        let sp = srv.peers()[0];
        assert_eq!(srv.steam_id(sp), Some(me));

        cli.send(cp, Channel::Reliable, b"hello over steam")
            .unwrap();
        srv.send(sp, Channel::ReliableUnordered, b"and back")
            .unwrap();
        cli.send(cp, Channel::UnreliableSequenced, b"sequenced")
            .unwrap();
        let (gs, gc) = poll_real(&mut srv, &mut cli, 10_000, |s, c| {
            data(s, Channel::Reliable).len() == 1 && data(c, Channel::ReliableUnordered).len() == 1
        });
        assert_eq!(
            data(&gs, Channel::Reliable),
            vec![b"hello over steam".to_vec()]
        );
        assert_eq!(
            data(&gc, Channel::ReliableUnordered),
            vec![b"and back".to_vec()]
        );
        println!(
            "sequenced arrived: {:?}",
            data(&gs, Channel::UnreliableSequenced)
        );

        cli.send(cp, Channel::Reliable, b"goodbye").unwrap();
        cli.disconnect(cp);
        let (gs, _) = poll_real(&mut srv, &mut cli, 10_000, |s, _| {
            s.iter()
                .any(|e| matches!(e, TransportEvent::Disconnected(..)))
        });
        println!("after the client left: {gs:?}");
        assert_eq!(data(&gs, Channel::Reliable), vec![b"goodbye".to_vec()]);
        assert!(
            gs.iter()
                .any(|e| matches!(e, TransportEvent::Disconnected(_, DisconnectReason::Remote)))
        );
    }

    // M8-STM-43: the same session handshake as M8-STM-40, over the real Steam networking (a player
    // connecting to their own listener). Needs the Steam client, its library on the path and
    // `PLATYPUS_STEAM_APP_ID`.
    #[test]
    #[ignore = "needs the Steam client, its library and PLATYPUS_STEAM_APP_ID"]
    fn on_the_real_steam_a_session_handshakes_and_exchanges_messages() {
        let Some(app) = std::env::var("PLATYPUS_STEAM_APP_ID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            return;
        };
        let steam = crate::connect(app, &[]).expect("Steam is running and its library is found");
        let me = platypus_engine_api::steam::Backend::user_id(&steam);
        let cfg = SessionConfig {
            schema_hash: 5,
            game_version: "t".into(),
            ..SessionConfig::default()
        };
        let mut srv = Session::server(SteamTransport::listen_steam(12).unwrap(), cfg.clone());
        let (client_t, _) = SteamTransport::connect_steam(me, 12).unwrap();
        let mut cli = Session::client(client_t, cfg, "steam", None);

        let start = std::time::Instant::now();
        let (mut joined, mut connected, mut got_up, mut got_down) = (false, false, false, false);
        while start.elapsed() < Duration::from_secs(20) && !(got_up && got_down) {
            let now = start.elapsed();
            for e in srv.update(now) {
                match e {
                    SessionEvent::PlayerJoined { player, .. } => {
                        joined = true;
                        srv.send(player, Channel::Reliable, b"hello player")
                            .unwrap();
                    }
                    SessionEvent::Message { bytes, .. } if bytes == b"hello server" => {
                        got_up = true
                    }
                    _ => {}
                }
            }
            for e in cli.update(now) {
                match e {
                    SessionEvent::Connected { .. } => {
                        connected = true;
                        cli.send(SERVER, Channel::Reliable, b"hello server")
                            .unwrap();
                    }
                    SessionEvent::Message { bytes, .. } if bytes == b"hello player" => {
                        got_down = true
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("handshake took {:?}", start.elapsed());
        assert!(joined && connected && got_up && got_down);
        assert_eq!(cli.phase(), Some(ClientPhase::Connected));
    }

    // M8-STM-40
    #[test]
    fn a_session_handshakes_and_exchanges_messages_over_the_steam_transport() {
        let net = FakeNet::default();
        let cfg = SessionConfig {
            schema_hash: 5,
            game_version: "t".into(),
            ..SessionConfig::default()
        };
        let server_t = server(&net);
        let mut srv = Session::server(server_t, cfg.clone());
        let (client_t, _) = client(&net, GUEST);
        let mut cli = Session::client(client_t, cfg, "steam", None);

        let (mut joined, mut connected, mut got_up, mut got_down) = (false, false, false, false);
        for i in 0..400u64 {
            let now = Duration::from_millis(i * 5);
            for e in srv.update(now) {
                match e {
                    SessionEvent::PlayerJoined { player, .. } => {
                        joined = true;
                        srv.send(player, Channel::Reliable, b"hello player")
                            .unwrap();
                    }
                    SessionEvent::Message { bytes, .. } if bytes == b"hello server" => {
                        got_up = true
                    }
                    _ => {}
                }
            }
            for e in cli.update(now) {
                match e {
                    SessionEvent::Connected { .. } => {
                        connected = true;
                        cli.send(SERVER, Channel::Reliable, b"hello server")
                            .unwrap();
                    }
                    SessionEvent::Message { bytes, .. } if bytes == b"hello player" => {
                        got_down = true
                    }
                    _ => {}
                }
            }
            if got_up && got_down {
                break;
            }
        }
        assert!(joined && connected && got_up && got_down);
        assert_eq!(cli.phase(), Some(ClientPhase::Connected));
    }
}
