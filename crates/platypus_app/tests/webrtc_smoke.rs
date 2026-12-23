// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A game can use WebRTC: the real host runs a one-file game in which two `RTCPeerConnection`s of
//! the same process connect, open a data channel, and echo a message (the same exchange as
//! web-ui's own loopback test, through Platypus's compiler and host loop). Headless: no window, no
//! GPU, and WebRTC kept on the loopback interface so there is no network and no firewall prompt.

use std::process::Command;
use std::time::Duration;

const GAME: &str = r#"
// Two peers in this process: a data channel between them, "hello" out, "echo hello" back.
const a = new RTCPeerConnection({ iceServers: [] });
const b = new RTCPeerConnection();
// Candidates wait until the other side has the description (as a signalling server's would).
const forB: RTCIceCandidateInit[] = [];
const forA: RTCIceCandidateInit[] = [];
let bReady = false;
let aReady = false;
const deliver = (to: RTCPeerConnection, c: RTCIceCandidateInit) => {
  to.addIceCandidate(c).catch((x: Error) => { console.log("candidate failed: " + x.message); });
};
a.addEventListener("icecandidate", (e: RTCPeerConnectionEvent) => {
  const c = e.candidate;
  if (c === null) return;
  if (bReady) deliver(b, c); else forB.push(c);
});
b.addEventListener("icecandidate", (e: RTCPeerConnectionEvent) => {
  const c = e.candidate;
  if (c === null) return;
  if (aReady) deliver(a, c); else forA.push(c);
});
b.addEventListener("datachannel", (e: RTCPeerConnectionEvent) => {
  const ch = e.channel;
  if (ch === null) return;
  ch.addEventListener("message", (m: RTCDataChannelMessageEvent) => {
    ch.send("echo " + m.data);
  });
});
const ch = a.createDataChannel("chat");
ch.addEventListener("open", () => {
  ch.send("hello");
});
ch.addEventListener("message", (m: RTCDataChannelMessageEvent) => {
  console.log("WEBRTC LOOPBACK OK: " + m.data);
  a.close();
  b.close();
  Application.quit(0);
});
async function main(): Promise<void> {
  const offer = await a.createOffer();
  await a.setLocalDescription(offer);
  await b.setRemoteDescription(offer);
  bReady = true;
  for (const c of forB) deliver(b, c);
  const answer = await b.createAnswer();
  await b.setLocalDescription(answer);
  await a.setRemoteDescription(answer);
  aReady = true;
  for (const c of forA) deliver(a, c);
}
main();
setTimeout(() => {
  console.log("WEBRTC LOOPBACK TIMED OUT");
  Application.quit(1);
}, 20000);
"#;

/// Runs a one-file game headless and returns its exit status and log.
fn run_game(name: &str, source: &str) -> (Option<std::process::ExitStatus>, String) {
    let dir = std::env::temp_dir().join(format!("platypus-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let game = dir.join("main.ts");
    std::fs::write(&game, source).unwrap();
    let log = dir.join("run.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_platypus-app"))
        .arg(&game)
        .arg("--headless")
        .env("PLATYPUS_LOG_FILE", &log)
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    (status, text)
}

// M8-RTC-03
#[test]
fn a_game_that_never_uses_the_web_apis_still_compiles_with_them_linked() {
    // `Promise.allSettled` (here only named in a string, as in the md-reader's bundled docs) asked
    // for result classes of the web APIs' promise types, which nobody wrote.
    let (status, text) = run_game(
        "settled",
        "console.log(\"Promise.allSettled\");\n\
         Promise.allSettled([Promise.resolve(1)]).then((r) => {\n\
           console.log(\"SETTLED \" + r.length);\n\
           Application.quit(0);\n\
         });\n",
    );
    assert!(text.contains("SETTLED 1"), "{status:?}\n{text}");
    assert!(status.is_some_and(|s| s.success()), "{status:?}\n{text}");
}

// M8-RTC-02
#[test]
fn a_game_opens_a_data_channel_between_two_peers_through_the_real_host() {
    if !platypus_net::socket_tests(
        "a_game_opens_a_data_channel_between_two_peers_through_the_real_host",
    ) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("platypus-rtc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let game = dir.join("main.ts");
    std::fs::write(&game, GAME).unwrap();
    let log = dir.join("run.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_platypus-app"))
        .arg(&game)
        .arg("--headless")
        .env("PLATYPUS_LOG_FILE", &log)
        .env("PLATYPUS_WEBRTC_LOOPBACK", "1")
        .spawn()
        .unwrap();
    // The game quits itself on success and on its own 20 s timeout; this is only a backstop.
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        text.contains("WEBRTC LOOPBACK OK: echo hello"),
        "no echo through the data channel; exit {status:?}; log:\n{text}"
    );
    assert!(status.is_some_and(|s| s.success()), "{status:?}\n{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
