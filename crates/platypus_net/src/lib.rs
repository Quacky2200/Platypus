// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Multiplayer's lower layers (M8.b; design `docs/research/multiplayer.md`).
//!
//! - [`transport`]: the [`Transport`] trait every way of moving bytes implements.
//! - [`loopback`]: an in-process transport for tests and single-machine games.
//! - [`conditioned`] (feature `net-debug`): latency, loss, duplication, reordering, bandwidth caps,
//!   blackholes, disconnects and freezes on top of any transport, seeded so a run replays.
//! - [`session`]: the handshake (protocol, schema and game version), player ids, reconnect tokens,
//!   heartbeats and round-trip time, timeouts and the slot grace period.
//! - [`wire`]: the byte format (fixed-width, varints, strings) that reads without panicking.

#[cfg(feature = "net-debug")]
pub mod conditioned;
pub mod host;
pub mod loopback;
pub mod replica;
pub mod schema;
pub mod session;
pub mod transport;
pub mod wire;

pub use loopback::{LoopbackHub, LoopbackTransport};
pub use session::{
    ClientPhase, PROTOCOL_VERSION, PlayerId, RejectReason, SERVER, Session, SessionConfig,
    SessionEvent, Token,
};
pub use transport::{Channel, DisconnectReason, NetError, PeerId, Time, Transport, TransportEvent};

/// Whether tests that open real sockets (QUIC, WebRTC, the debugger's TCP port, even on loopback)
/// run: only with `PLATYPUS_NET_TESTS=1` (or ts-native's `TS_NATIVE_NET_TESTS=1`), because a
/// listening socket can bring up the firewall's prompt. A skipped test says so and passes.
pub fn socket_tests(name: &str) -> bool {
    let on = ["PLATYPUS_NET_TESTS", "TS_NATIVE_NET_TESTS"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| v == "1"));
    if !on {
        eprintln!("skipped {name}: it opens sockets (set PLATYPUS_NET_TESTS=1 to run it)");
    }
    on
}
