// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The app's half of `Voice` (design `docs/research/webrtc-voice.md`): opens the microphone and feeds
//! it to the codec, and plays each speaker the codec decoded on the mixer, on the audio emitter or
//! bus the game attached the player to (the master otherwise). Packets and player ids are the
//! network's (`platypus_engine_api::voice`, `network::update`); this file owns the devices.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use platypus_audio::{Capture, LiveFeed, Mixer};
use platypus_engine_api::voice::{self, Request};

/// Voices play as mixer instances `BASE + player`, far from the ids scripts hand out.
const BASE: u32 = 0x7f00_0000;
/// Decoded voice is 48 kHz mono.
const RATE: u32 = platypus_voice::RATE;

struct Speaker {
    feed: LiveFeed,
}

#[derive(Default)]
struct State {
    capture: Option<Capture>,
    speakers: HashMap<u32, Speaker>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn track_of(player: u32) -> Option<u32> {
    voice::route(player).flatten().map(|e| e as u32)
}

fn stop_all(s: &mut State) {
    if let Some(c) = s.capture.take() {
        c.feed().clear_tap();
    }
    for (_, sp) in s.speakers.drain() {
        sp.feed.stop();
    }
}

/// The chosen microphone (the default if none or gone), feeding `voice`.
fn open(voice: &std::sync::Arc<platypus_voice::Voice>) -> Result<Capture, String> {
    let capture = Capture::start_named(Some(&voice::input()))?;
    let sink = voice.clone();
    capture
        .feed()
        .set_tap(move |rate, block| sink.push_input(rate, 1, block));
    Ok(capture)
}

/// Moves a running microphone to the device chosen now; on failure voice stops, saying why.
fn reopen(s: &mut State) {
    let Some(old) = s.capture.take() else { return };
    old.feed().clear_tap();
    drop(old);
    let Some(v) = voice::current() else { return };
    match open(&v) {
        Ok(c) => s.capture = Some(c),
        Err(e) => {
            tracing::warn!("voice: {e}");
            stop_all(s);
            voice::install(None, &e);
        }
    }
}

fn start(s: &mut State) {
    if s.capture.is_some() {
        return;
    }
    let started = platypus_voice::Voice::new().and_then(|v| Ok((v.clone(), open(&v)?)));
    match started {
        Ok((v, capture)) => {
            s.capture = Some(capture);
            voice::install(Some(v), "");
        }
        Err(e) => {
            tracing::warn!("voice: {e}");
            voice::install(None, &e);
        }
    }
}

/// Serves what scripts asked for; true while voice is on (it needs the mixer).
pub(crate) fn serve() -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        for request in voice::take_requests() {
            match request {
                Request::Start => start(&mut s),
                Request::Stop => {
                    stop_all(&mut s);
                    voice::install(None, "");
                }
                // A new attachment replays the speaker on its new track.
                Request::Attach { player, .. } => {
                    if let Some(sp) = s.speakers.remove(&player) {
                        sp.feed.stop();
                    }
                }
                Request::RefreshDevices => voice::set_devices(Capture::devices()),
                Request::SetInput(_) => reopen(&mut s),
            }
        }
        if let Some(c) = &s.capture {
            voice::set_level(f64::from(c.feed().level()));
        }
        s.capture.is_some()
    })
}

/// Moves each speaker's decoded audio into its mixer instance, starting one when it first speaks.
pub(crate) fn pump(mixer: &mut dyn Mixer) {
    let Some(v) = voice::current() else {
        return;
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let gone: Vec<u32> = s
            .speakers
            .keys()
            .filter(|p| !v.speakers().contains(p))
            .copied()
            .collect();
        for p in gone {
            if let Some(sp) = s.speakers.remove(&p) {
                sp.feed.stop();
            }
        }
        let mut block = vec![0f32; RATE as usize / 10];
        for player in v.speakers() {
            if v.buffered(player) == 0 && !s.speakers.contains_key(&player) {
                continue;
            }
            let sp = match s.speakers.entry(player) {
                Entry::Occupied(o) => o.into_mut(),
                Entry::Vacant(slot) => {
                    let feed = LiveFeed::new(RATE);
                    if let Err(e) =
                        mixer.play_live(BASE + player, feed.clone(), track_of(player), 1.0)
                    {
                        tracing::warn!("voice: player {player} can't be played: {e}");
                        continue;
                    }
                    slot.insert(Speaker { feed })
                }
            };
            loop {
                let n = v.read(player, &mut block);
                if n == 0 {
                    break;
                }
                sp.feed.push(&block[..n]);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // M8-VOX-10
    #[test]
    fn a_speakers_decoded_voice_drains_into_a_mixer_instance_and_a_leaver_stops() {
        let Ok(v) = platypus_voice::Voice::new() else {
            return; // no Opus in this build
        };
        voice::reset();
        voice::install(Some(v.clone()), "");
        // A packet from player 5, made by a second codec as a far player's microphone would.
        let far = platypus_voice::Voice::new().unwrap();
        far.push_input(48_000, 1, &vec![0.4; 960 * 4]);
        for p in far.take_outgoing() {
            voice::receive(5, &p);
        }
        assert!(v.buffered(5) > 0);
        let mut mixer = platypus_audio::open_mixer(true);
        pump(mixer.as_mut());
        assert_eq!(v.buffered(5), 0, "the voice moved into the mixer's feed");
        STATE.with(|s| assert!(s.borrow().speakers.contains_key(&5)));
        voice::player_gone(5);
        pump(mixer.as_mut());
        STATE.with(|s| assert!(s.borrow().speakers.is_empty()));
        STATE.with(|s| stop_all(&mut s.borrow_mut()));
        voice::reset();
    }
}
