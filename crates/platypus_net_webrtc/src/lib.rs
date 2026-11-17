// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The WebRTC transport (Path C of `docs/steam-multiplayer.md`).
//!
//! Each peer is one `RTCPeerConnection` with four *negotiated* data channels (both sides make
//! them with the same ids, so no channel announcements are needed), one per [`Channel`]:
//!
//! | id | label | ordered | retransmits | for |
//! |---|---|---|---|---|
//! | 0 | `u` | no | 0 | `Unreliable` |
//! | 1 | `s` | yes | 0 | `UnreliableSequenced` (in order; a lost one is skipped, never replayed late) |
//! | 2 | `r` | yes | all | `Reliable` |
//! | 3 | `ru` | no | all | `ReliableUnordered` |
//!
//! The offer, the answer and the ICE candidates go through a [`Signaller`] (a lobby's chat, or an
//! in-memory hub). Connecting is `connect(address)`: this side offers, the other (which called
//! `listen`) answers. A connection counts as up, and `Connected` is reported, once all four
//! channels are open; data that arrives earlier is held back until then.
//!
//! Everything network-facing runs on a private tokio runtime; the game thread only calls
//! [`Transport::send`], [`Transport::poll`] and the signalling methods.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use platypus_net::{Channel, DisconnectReason, NetError, PeerId, Time, Transport, TransportEvent};
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent, RTCPeerConnectionState,
    RTCSessionDescription,
};

pub mod signal;
pub use signal::{LobbyChat, LobbySignaller, MemoryHub, MemorySignaller, Signaller};

/// The largest message any channel carries: below the 16 KiB every WebRTC stack accepts.
const MAX_MESSAGE: usize = 16 * 1024 - 64;
/// How long a connection may take to come up before it is given up on.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// The most a clean close waits for queued reliable messages to leave.
const FLUSH_LIMIT: Duration = Duration::from_millis(1500);

/// Channel index -> (label, ordered, max retransmits). The order is `Channel::ALL`'s.
const LAYOUT: [(&str, bool, Option<u16>); 4] = [
    ("u", false, Some(0)),
    ("s", true, Some(0)),
    ("r", true, None),
    ("ru", false, None),
];

fn index(c: Channel) -> usize {
    match c {
        Channel::Unreliable => 0,
        Channel::UnreliableSequenced => 1,
        Channel::Reliable => 2,
        Channel::ReliableUnordered => 3,
    }
}

/// How connections find each other and what they may use.
#[derive(Debug, Clone)]
pub struct WebRtcConfig {
    /// STUN / TURN URLs (`stun:stun.example.com:3478`). None: host candidates only, enough on one
    /// network; across routers a STUN server is what makes a direct connection possible.
    pub ice_servers: Vec<String>,
    /// The local addresses candidates are gathered on (`0.0.0.0:0`: every interface).
    pub udp_addrs: Vec<String>,
    /// mDNS (`.local`) candidate names. Off: it listens on port 5353, which makes a firewall ask,
    /// and a game has no browser privacy rule that needs it.
    pub mdns: bool,
}

impl Default for WebRtcConfig {
    fn default() -> Self {
        WebRtcConfig {
            ice_servers: Vec::new(),
            udp_addrs: vec!["0.0.0.0:0".into()],
            mdns: false,
        }
    }
}

impl WebRtcConfig {
    /// Loopback only: no network, no firewall prompt (tests and one-machine runs).
    pub fn loopback() -> Self {
        WebRtcConfig {
            udp_addrs: vec!["127.0.0.1:0".into()],
            ..Default::default()
        }
    }
}

/// What the game thread asks a peer's task to do.
enum Cmd {
    Send(usize, Vec<u8>),
    Close,
}

/// What signalling gives a peer's task.
enum Sig {
    Offer(String),
    Answer(String),
    Candidate(String),
}

/// A peer as the game thread sees it.
struct PeerCtl {
    cmd: UnboundedSender<Cmd>,
    sig: UnboundedSender<Sig>,
    /// The signalling address and connection id this peer's messages carry.
    route: (u64, u64),
}

/// What the runtime tells the game thread, besides transport events: signalling to send.
struct Outgoing {
    to: u64,
    text: String,
}

/// WebRTC as a [`Transport`]. Make one with [`WebRtcTransport::new`], then [`listen`] to accept
/// peers, [`connect`] to reach one, or both.
///
/// [`listen`]: WebRtcTransport::listen
/// [`connect`]: WebRtcTransport::connect
pub struct WebRtcTransport {
    rt: Option<Runtime>,
    signaller: Box<dyn Signaller>,
    config: Arc<WebRtcConfig>,
    peers: HashMap<PeerId, PeerCtl>,
    /// (signalling address, connection id) -> peer.
    routes: HashMap<(u64, u64), PeerId>,
    events: Receiver<TransportEvent>,
    event_tx: Sender<TransportEvent>,
    outgoing: Receiver<Outgoing>,
    outgoing_tx: Sender<Outgoing>,
    next_peer: u64,
    next_sid: u64,
    connected: HashSet<PeerId>,
    listening: Option<usize>,
    live: Arc<AtomicUsize>,
}

impl WebRtcTransport {
    pub fn new(
        signaller: impl Signaller + 'static,
        config: WebRtcConfig,
    ) -> Result<Self, NetError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("platypus-webrtc")
            .enable_all()
            .build()
            .map_err(|e| NetError::Other(format!("runtime: {e}")))?;
        let (event_tx, events) = channel();
        let (outgoing_tx, outgoing) = channel();
        // Connection ids only need to differ between attempts to one address.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Ok(WebRtcTransport {
            rt: Some(rt),
            signaller: Box::new(signaller),
            config: Arc::new(config),
            peers: HashMap::new(),
            routes: HashMap::new(),
            events,
            event_tx,
            outgoing,
            outgoing_tx,
            next_peer: 1,
            next_sid: seed | 1,
            connected: HashSet::new(),
            listening: None,
            live: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Accepts offers from any address, up to `max_peers` connections at once.
    pub fn listen(&mut self, max_peers: usize) {
        self.listening = Some(max_peers);
    }

    /// Offers a connection to the transport listening at signalling address `to`. The peer id is
    /// reported at once; `Connected` follows when the channels open, or `Disconnected` with the
    /// reason it failed.
    pub fn connect(&mut self, to: u64) -> Result<PeerId, NetError> {
        let sid = self.next_sid;
        self.next_sid += 2;
        Ok(self.spawn_peer(to, sid, true))
    }

    fn rt(&self) -> &Runtime {
        self.rt.as_ref().expect("the runtime lives until drop")
    }

    fn spawn_peer(&mut self, remote: u64, sid: u64, offerer: bool) -> PeerId {
        let peer = self.next_peer;
        self.next_peer += 1;
        let (cmd, cmd_rx) = unbounded_channel();
        let (sig, sig_rx) = unbounded_channel();
        self.peers.insert(
            peer,
            PeerCtl {
                cmd,
                sig,
                route: (remote, sid),
            },
        );
        self.routes.insert((remote, sid), peer);
        let ctx = PeerTask {
            peer,
            remote,
            sid,
            offerer,
            config: self.config.clone(),
            events: self.event_tx.clone(),
            outgoing: self.outgoing_tx.clone(),
            cmd_rx,
            sig_rx,
            live: self.live.clone(),
        };
        self.live.fetch_add(1, Ordering::SeqCst);
        self.rt().spawn(run_peer(ctx));
        peer
    }

    /// Moves signalling in and out: answers new offers, hands the rest to the peer it is for.
    fn pump_signalling(&mut self) {
        for (from, text) in self.signaller.poll() {
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let (Some(sid), Some(kind), Some(data)) = (
                v["sid"].as_u64(),
                v["k"].as_str(),
                v["d"].as_str().map(str::to_string),
            ) else {
                continue;
            };
            let sig = match kind {
                "offer" => Sig::Offer(data),
                "answer" => Sig::Answer(data),
                "cand" => Sig::Candidate(data),
                _ => continue,
            };
            let peer = match self.routes.get(&(from, sid)) {
                Some(p) => *p,
                None => {
                    // Only an offer starts a connection, and only when listening with room.
                    let room = self.listening.is_some_and(|max| self.peers.len() < max);
                    if !(matches!(sig, Sig::Offer(_)) && room) {
                        continue;
                    }
                    self.spawn_peer(from, sid, false)
                }
            };
            if let Some(ctl) = self.peers.get(&peer) {
                let _ = ctl.sig.send(sig);
            }
        }
        while let Ok(o) = self.outgoing.try_recv() {
            self.signaller.send(o.to, &o.text);
        }
    }
}

impl Drop for WebRtcTransport {
    fn drop(&mut self) {
        for ctl in self.peers.values() {
            let _ = ctl.cmd.send(Cmd::Close);
        }
        // The tasks close their connections; wait a moment for that, then stop the runtime.
        let start = std::time::Instant::now();
        while self.live.load(Ordering::SeqCst) > 0 && start.elapsed() < Duration::from_millis(1500)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

impl Transport for WebRtcTransport {
    fn send(&mut self, peer: PeerId, channel: Channel, data: &[u8]) -> Result<(), NetError> {
        if data.len() > MAX_MESSAGE {
            return Err(NetError::TooLarge {
                len: data.len(),
                max: MAX_MESSAGE,
            });
        }
        if !self.connected.contains(&peer) {
            return Err(NetError::UnknownPeer(peer));
        }
        let ctl = self.peers.get(&peer).ok_or(NetError::UnknownPeer(peer))?;
        ctl.cmd
            .send(Cmd::Send(index(channel), data.to_vec()))
            .map_err(|_| NetError::UnknownPeer(peer))
    }

    fn poll(&mut self, _now: Time) -> Vec<TransportEvent> {
        self.pump_signalling();
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match &event {
                TransportEvent::Connected(p) => {
                    self.connected.insert(*p);
                }
                TransportEvent::Disconnected(p, _) => {
                    self.connected.remove(p);
                    if let Some(ctl) = self.peers.remove(p) {
                        self.routes.remove(&ctl.route);
                    }
                }
                TransportEvent::Data { .. } => {}
            }
            out.push(event);
        }
        out
    }

    fn disconnect(&mut self, peer: PeerId) {
        if let Some(ctl) = self.peers.get(&peer) {
            let _ = ctl.cmd.send(Cmd::Close);
        }
    }

    fn peers(&self) -> Vec<PeerId> {
        let mut v: Vec<_> = self.connected.iter().copied().collect();
        v.sort_unstable();
        v
    }

    fn max_unreliable(&self) -> usize {
        // SCTP fragments larger messages, but one datagram per packet is what keeps loss cheap.
        1200
    }
}

/// Everything one peer's task needs.
struct PeerTask {
    peer: PeerId,
    remote: u64,
    sid: u64,
    offerer: bool,
    config: Arc<WebRtcConfig>,
    events: Sender<TransportEvent>,
    outgoing: Sender<Outgoing>,
    cmd_rx: UnboundedReceiver<Cmd>,
    sig_rx: UnboundedReceiver<Sig>,
    live: Arc<AtomicUsize>,
}

/// Counts a task as live until it ends, however it ends.
struct Live(Arc<AtomicUsize>);
impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a channel's reader reports to the peer's task.
enum Inner {
    Open(usize),
    Data(usize, Vec<u8>),
    Closed,
}

/// Forwards the connection's events (candidates to signalling, state to the task).
struct Handler {
    remote: u64,
    sid: u64,
    outgoing: Sender<Outgoing>,
    state: UnboundedSender<RTCPeerConnectionState>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json()
            && let Ok(text) = serde_json::to_string(&init)
        {
            let _ = self.outgoing.send(Outgoing {
                to: self.remote,
                text: signal_text(self.sid, "cand", &text),
            });
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.state.send(state);
    }
}

fn signal_text(sid: u64, kind: &str, data: &str) -> String {
    json!({ "sid": sid, "k": kind, "d": data }).to_string()
}

async fn build(
    config: &WebRtcConfig,
    handler: Arc<Handler>,
) -> Result<(Arc<dyn PeerConnection>, Vec<Arc<dyn DataChannel>>), String> {
    let servers = config
        .ice_servers
        .iter()
        .map(|u| RTCIceServer {
            urls: vec![u.clone()],
            username: String::new(),
            credential: String::new(),
        })
        .collect();
    let mut builder = PeerConnectionBuilder::new();
    if !config.mdns {
        builder = builder.with_setting_engine(
            webrtc::peer_connection::SettingEngineBuilder::new()
                .with_multicast_dns_mode(::rtc::ice::mdns::MulticastDnsMode::Disabled)
                .build(),
        );
    }
    let pc = builder
        .with_configuration(
            RTCConfigurationBuilder::default()
                .with_ice_servers(servers)
                .build(),
        )
        .with_handler(handler)
        .with_udp_addrs(config.udp_addrs.clone())
        .build()
        .await
        .map_err(|e| format!("the connection could not start: {e}"))?;
    let pc: Arc<dyn PeerConnection> = Arc::new(pc);
    let mut channels = Vec::new();
    for (id, (label, ordered, retransmits)) in LAYOUT.iter().enumerate() {
        let init = RTCDataChannelInit {
            ordered: *ordered,
            protocol: String::new(),
            max_retransmits: *retransmits,
            max_packet_life_time: None,
            negotiated: Some(id as u16),
        };
        channels.push(
            pc.create_data_channel(label, Some(init))
                .await
                .map_err(|e| format!("channel {label}: {e}"))?,
        );
    }
    Ok((pc, channels))
}

/// Reads one channel's events until it closes.
async fn read_channel(i: usize, dc: Arc<dyn DataChannel>, tx: UnboundedSender<Inner>) {
    while let Some(ev) = dc.poll().await {
        let out = match ev {
            DataChannelEvent::OnOpen => Inner::Open(i),
            DataChannelEvent::OnMessage(m) => Inner::Data(i, m.data.to_vec()),
            DataChannelEvent::OnClose => {
                let _ = tx.send(Inner::Closed);
                break;
            }
            _ => continue,
        };
        if tx.send(out).is_err() {
            break;
        }
    }
    let _ = tx.send(Inner::Closed);
}

fn channel_of(i: usize) -> Channel {
    Channel::ALL[i]
}

/// Waits (briefly) for the reliable channel to hand its queued bytes to the network.
async fn flush(dc: &Arc<dyn DataChannel>) {
    let start = tokio::time::Instant::now();
    while start.elapsed() < FLUSH_LIMIT {
        if dc.outstanding_bytes().await.unwrap_or(0) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // One more beat so the last packet is acknowledged before the connection closes.
    tokio::time::sleep(Duration::from_millis(30)).await;
}

async fn run_peer(mut t: PeerTask) {
    let _live = Live(t.live.clone());
    let peer = t.peer;
    let fail = |events: &Sender<TransportEvent>, why: String| {
        let _ = events.send(TransportEvent::Disconnected(
            peer,
            DisconnectReason::Error(why),
        ));
    };
    let (state_tx, mut state_rx) = unbounded_channel();
    let handler = Arc::new(Handler {
        remote: t.remote,
        sid: t.sid,
        outgoing: t.outgoing.clone(),
        state: state_tx,
    });
    let (pc, channels) = match build(&t.config, handler).await {
        Ok(x) => x,
        Err(e) => return fail(&t.events, e),
    };
    let (inner_tx, mut inner_rx) = unbounded_channel();
    for (i, dc) in channels.iter().enumerate() {
        tokio::spawn(read_channel(i, dc.clone(), inner_tx.clone()));
    }
    drop(inner_tx);

    // The offerer sends its offer now; the answerer waits for the one that started it.
    let mut have_remote = false;
    let mut pending: Vec<String> = Vec::new();
    if t.offerer {
        let sent = async {
            let offer = pc.create_offer(None).await.map_err(|e| e.to_string())?;
            pc.set_local_description(offer)
                .await
                .map_err(|e| e.to_string())?;
            let d = pc
                .local_description()
                .await
                .ok_or_else(|| "no local description".to_string())?;
            serde_json::to_string(&d).map_err(|e| e.to_string())
        }
        .await;
        match sent {
            Ok(text) => {
                let _ = t.outgoing.send(Outgoing {
                    to: t.remote,
                    text: signal_text(t.sid, "offer", &text),
                });
            }
            Err(e) => {
                let _ = pc.close().await;
                return fail(&t.events, format!("offer: {e}"));
            }
        }
    }

    let mut open = [false; 4];
    let mut up = false;
    let mut held: Vec<(usize, Vec<u8>)> = Vec::new();
    let deadline = tokio::time::sleep(CONNECT_TIMEOUT);
    tokio::pin!(deadline);
    let mut local_close = false;
    let reason = loop {
        tokio::select! {
            () = &mut deadline, if !up => {
                break DisconnectReason::Error("the connection did not come up in time".into());
            }
            sig = t.sig_rx.recv() => {
                let Some(sig) = sig else { break DisconnectReason::Local };
                let r: Result<(), String> = async {
                    match sig {
                        Sig::Offer(d) if !t.offerer && !have_remote => {
                            let desc: RTCSessionDescription =
                                serde_json::from_str(&d).map_err(|e| e.to_string())?;
                            pc.set_remote_description(desc).await.map_err(|e| e.to_string())?;
                            have_remote = true;
                            let answer = pc.create_answer(None).await.map_err(|e| e.to_string())?;
                            pc.set_local_description(answer).await.map_err(|e| e.to_string())?;
                            let local = pc
                                .local_description()
                                .await
                                .ok_or_else(|| "no local description".to_string())?;
                            let text = serde_json::to_string(&local).map_err(|e| e.to_string())?;
                            let _ = t.outgoing.send(Outgoing {
                                to: t.remote,
                                text: signal_text(t.sid, "answer", &text),
                            });
                        }
                        Sig::Answer(d) if t.offerer && !have_remote => {
                            let desc: RTCSessionDescription =
                                serde_json::from_str(&d).map_err(|e| e.to_string())?;
                            pc.set_remote_description(desc).await.map_err(|e| e.to_string())?;
                            have_remote = true;
                        }
                        Sig::Candidate(c) => pending.push(c),
                        // A repeated or misdirected offer or answer: ignored.
                        _ => {}
                    }
                    if have_remote {
                        for c in pending.drain(..) {
                            let init: RTCIceCandidateInit =
                                serde_json::from_str(&c).map_err(|e| e.to_string())?;
                            if !init.candidate.is_empty() {
                                pc.add_ice_candidate(init).await.map_err(|e| e.to_string())?;
                            }
                        }
                    }
                    Ok(())
                }
                .await;
                if let Err(e) = r {
                    break DisconnectReason::Error(format!("signalling: {e}"));
                }
            }
            cmd = t.cmd_rx.recv() => match cmd {
                Some(Cmd::Send(i, bytes)) => {
                    if up {
                        let _ = channels[i].send(bytes::BytesMut::from(bytes.as_slice())).await;
                    }
                }
                Some(Cmd::Close) | None => {
                    local_close = true;
                    // Let queued reliable messages (a goodbye) leave before the connection goes.
                    if up {
                        flush(&channels[2]).await;
                    }
                    break DisconnectReason::Local;
                }
            },
            state = state_rx.recv() => match state {
                Some(RTCPeerConnectionState::Failed) => {
                    break if up {
                        DisconnectReason::TimedOut
                    } else {
                        DisconnectReason::Error("the connection failed".into())
                    };
                }
                Some(RTCPeerConnectionState::Closed) => break DisconnectReason::Remote,
                Some(_) => {}
                None => break DisconnectReason::Remote,
            },
            ev = inner_rx.recv() => match ev {
                Some(Inner::Open(i)) => {
                    open[i] = true;
                    if !up && open.iter().all(|o| *o) {
                        up = true;
                        let _ = t.events.send(TransportEvent::Connected(peer));
                        for (i, bytes) in held.drain(..) {
                            let _ = t.events.send(TransportEvent::Data {
                                peer,
                                channel: channel_of(i),
                                bytes,
                            });
                        }
                    }
                }
                Some(Inner::Data(i, bytes)) => {
                    if up {
                        let _ = t.events.send(TransportEvent::Data {
                            peer,
                            channel: channel_of(i),
                            bytes,
                        });
                    } else {
                        held.push((i, bytes));
                    }
                }
                // The reliable channel closing is the other side hanging up (webrtc-rs reports the
                // connection state late); an unreliable one closing alone means the same.
                Some(Inner::Closed) | None => break DisconnectReason::Remote,
            },
        }
    };
    let _ = pc.close().await;
    let reason = if local_close {
        DisconnectReason::Local
    } else {
        reason
    };
    let _ = t.events.send(TransportEvent::Disconnected(peer, reason));
}

#[cfg(test)]
mod tests;
