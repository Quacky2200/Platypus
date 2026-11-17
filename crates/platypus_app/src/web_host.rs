// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The host's half of web-ui's web APIs (`fetch`, `WebSocket`, `RTCPeerConnection`, ..: which are
//! linked is `platypus_engine_api::web_apis`). The compiler already knows them through the engine
//! manifests; the host tells them who the app is once at start-up and pumps their tasks every frame,
//! which is where a request's answer, a timer-less event or a data channel's message reaches the
//! game. Without the linked APIs both calls do nothing.

/// Names the app to the web APIs. `PLATYPUS_WEBRTC_LOOPBACK=1` keeps WebRTC on the loopback
/// interface, off mDNS (tests: no network and no firewall prompt).
pub fn start(game_name: &str) {
    if !platypus_engine_api::web_apis::linked() {
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    platypus_engine_api::web_apis::init("Platypus", game_name, &args);
    if std::env::var_os("PLATYPUS_WEBRTC_LOOPBACK").is_some_and(|v| v != "0") {
        platypus_engine_api::web_apis::webrtc_loopback_only();
    }
}

/// Settles what the web APIs finished since the last frame: the callbacks of requests, sockets and
/// data channels run here, on the game thread.
pub fn pump() {
    ts_api::task::pump();
}
