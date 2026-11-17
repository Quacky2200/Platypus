// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! web-ui's web APIs, as far as the host links them: `fetch`, `WebSocket`, `URL` and the rest of its
//! networking (feature `web-net`), and `RTCPeerConnection` / `RTCDataChannel` (feature `webrtc`).
//! They are `#[ts_api]` plugins like the engine's own namespaces, so a game calls them as native
//! code with no JavaScript, and they come in the same way: [`manifests`] is part of
//! [`crate::manifests`] (the compiler and `types/platypus.d.ts` read it; reading a manifest also
//! registers the plugin's shims for the JIT), and the host calls [`init`] once and pumps
//! `ts_api::task` every frame (their results, timers and events settle there).
//!
//! Which APIs there are is decided by the features this crate is built with: the host and
//! `platypus-build` use the same ones (both take the defaults), otherwise a game would compile
//! against calls the host does not have, which the host reports when it loads the program.

/// The manifest (JSON) of every web API linked in; empty without the `web-net` feature.
pub fn manifests() -> Vec<String> {
    #[cfg(feature = "web-net")]
    {
        web_api::plugins()
            .into_iter()
            .map(|ns| ns.to_json())
            .collect()
    }
    #[cfg(not(feature = "web-net"))]
    {
        Vec::new()
    }
}

/// Whether any web API is linked in.
pub fn linked() -> bool {
    cfg!(feature = "web-net")
}

/// Whether `RTCPeerConnection` and `RTCDataChannel` are linked in.
pub fn webrtc_linked() -> bool {
    cfg!(feature = "webrtc")
}

/// Keeps WebRTC's ICE on the loopback interface and off mDNS: two peers in one process connect with
/// no network and no firewall prompt (tests; the host does it for `PLATYPUS_WEBRTC_LOOPBACK=1`).
pub fn webrtc_loopback_only() {
    #[cfg(feature = "webrtc")]
    {
        web_api::webrtc::set_udp_addrs(vec!["127.0.0.1:0".to_string()]);
        web_api::webrtc::set_mdns(false);
    }
}

/// Tells the web APIs who the app is (the folders they keep data in): the host's product name, the
/// game's name and the program's arguments. Once, at start-up.
pub fn init(product: &str, name: &str, args: &[String]) {
    #[cfg(feature = "web-net")]
    web_api::init(&web_api::AppInfo {
        product,
        name,
        args,
    });
    #[cfg(not(feature = "web-net"))]
    let _ = (product, name, args);
}

#[cfg(test)]
mod tests {
    use super::*;

    // M8-RTC-01
    #[test]
    fn the_linked_web_apis_are_in_the_engine_manifests_and_say_so() {
        let ours = manifests();
        assert_eq!(linked(), !ours.is_empty());
        let all = crate::manifests();
        for m in &ours {
            assert!(all.contains(m), "a web API manifest is part of manifests()");
        }
        if webrtc_linked() {
            assert!(
                ours.iter().any(|m| m.contains("RTCPeerConnection")),
                "the webrtc feature brings RTCPeerConnection"
            );
        }
        if !linked() {
            assert!(ours.is_empty());
        }
    }
}
