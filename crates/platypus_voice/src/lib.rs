// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Voice chat over the transport's connections (docs/research/webrtc-voice.md).
//!
//! A [`Voice`] is shared by the game thread, a microphone thread and the connections' tasks:
//!
//! - **Sending:** the microphone pushes samples with [`Voice::push_input`] (any rate, any channel
//!   count). They become 48 kHz mono, are gated (silence is not sent; push-to-talk closes the gate),
//!   cut into 20 ms frames and Opus-encoded once; each connected peer gets a copy of the packet.
//! - **Receiving:** a connection's task gives every received Opus packet to [`Voice::receive`], which
//!   decodes it into that peer's buffer; the mixer drains it with [`Voice::read`].
//!
//! Nothing here touches the network, so it is tested with packets passed by hand.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Who is speaking: the host's player id (0 is the server itself).
pub type PeerId = u32;

/// Opus's rate on the wire and the rate [`Voice::read`] gives.
pub const RATE: u32 = 48_000;
/// One 20 ms frame, in mono samples.
pub const FRAME: usize = 960;
/// Bits a second: clear speech.
const BITRATE: i32 = 32_000;
/// Louder than this (RMS of a frame) opens the gate.
const GATE: f32 = 0.004;
/// Frames the gate stays open after the voice stops (so word ends are not clipped).
const HANGOVER: u32 = 12;
/// Received audio kept per peer, at most; more means the mixer isn't draining it, so the oldest goes.
const MAX_BUFFERED: usize = RATE as usize / 2;
/// Packets kept for the host at most.
const MAX_OUTBOX: usize = 75;
/// A peer counts as speaking this long after its last voiced packet.
const SPEAKING_FOR: Duration = Duration::from_millis(300);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Why voice can't run.
pub fn available() -> Result<(), String> {
    if opus::available() {
        Ok(())
    } else {
        Err("voice needs Opus, and this build has none (set OPUS_SRC to Firefox's media/libopus when building)".into())
    }
}

/// What is sent: an encoded packet and how long it lasts.
pub type Packet = Vec<u8>;

struct Encoding {
    enc: Option<opus::Encoder>,
    /// 48 kHz mono samples not yet a whole frame.
    pending: Vec<f32>,
    /// The resampler's position between the last two input samples, and the last one.
    phase: f64,
    last: f32,
    /// Frames of gate left.
    open_for: u32,
}

struct Remote {
    pcm: VecDeque<f32>,
    dec: Option<opus::Decoder>,
    last_voice: Option<Instant>,
    volume: f32,
    muted: bool,
}

impl Remote {
    fn new() -> Remote {
        Remote {
            pcm: VecDeque::new(),
            dec: opus::Decoder::new(RATE, 1).ok(),
            last_voice: None,
            volume: 1.0,
            muted: false,
        }
    }
}

/// The voice chat of one transport. Cheap to share (`Arc`).
pub struct Voice {
    encoding: Mutex<Encoding>,
    /// Encoded packets waiting for the host to send them.
    outbox: Mutex<VecDeque<Packet>>,
    remotes: Mutex<HashMap<PeerId, Remote>>,
    /// Push-to-talk: when `false` nothing is sent. Always `true` for open-mic.
    transmit: AtomicBool,
    muted: AtomicBool,
    /// The microphone gain, as `f32` bits.
    gain: AtomicU32,
    last_local_voice: Mutex<Option<Instant>>,
}

impl Voice {
    /// A voice chat, or why there can't be one.
    pub fn new() -> Result<Arc<Voice>, String> {
        available()?;
        let mut enc =
            opus::Encoder::new(RATE, 1, opus::Application::Voip).map_err(|e| e.to_string())?;
        let _ = enc.set_bitrate(BITRATE);
        let _ = enc.set_inband_fec(true);
        let _ = enc.set_packet_loss_perc(5);
        Ok(Arc::new(Voice {
            encoding: Mutex::new(Encoding {
                enc: Some(enc),
                pending: Vec::new(),
                phase: 0.0,
                last: 0.0,
                open_for: 0,
            }),
            outbox: Mutex::new(VecDeque::new()),
            remotes: Mutex::new(HashMap::new()),
            transmit: AtomicBool::new(true),
            muted: AtomicBool::new(false),
            gain: AtomicU32::new(1.0f32.to_bits()),
            last_local_voice: Mutex::new(None),
        }))
    }

    /// The packets encoded since the last call, oldest first: the host sends each (as `NetHost`'s
    /// voice message) once a frame. Capped, so a game that never sends them does not grow it.
    pub fn take_outgoing(&self) -> Vec<Packet> {
        lock(&self.outbox).drain(..).collect()
    }

    /// A speaker left: its buffered audio goes.
    pub fn remove_peer(&self, peer: PeerId) {
        lock(&self.remotes).remove(&peer);
    }

    /// Push-to-talk: `false` stops sending (the gate closes at once).
    pub fn set_transmit(&self, on: bool) {
        self.transmit.store(on, Ordering::Relaxed);
    }

    /// Mutes the microphone: like push-to-talk off, kept apart so a game can have both.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    /// The microphone's gain (1.0: as is).
    pub fn set_input_gain(&self, gain: f32) {
        self.gain
            .store(gain.clamp(0.0, 8.0).to_bits(), Ordering::Relaxed);
    }

    /// How loud `peer` plays (0..=2) and whether it is muted for this player.
    pub fn set_volume(&self, peer: PeerId, volume: f32) {
        lock(&self.remotes)
            .entry(peer)
            .or_insert_with(Remote::new)
            .volume = volume.clamp(0.0, 2.0);
    }

    pub fn set_peer_muted(&self, peer: PeerId, muted: bool) {
        lock(&self.remotes)
            .entry(peer)
            .or_insert_with(Remote::new)
            .muted = muted;
    }

    /// Whether `peer` (`None`: this player) spoke within the last moments.
    pub fn speaking(&self, peer: Option<PeerId>) -> bool {
        let at = match peer {
            None => *lock(&self.last_local_voice),
            Some(p) => lock(&self.remotes).get(&p).and_then(|r| r.last_voice),
        };
        at.is_some_and(|t| t.elapsed() < SPEAKING_FOR)
    }

    /// Microphone samples (`channels` interleaved, at `rate`). Encodes and sends what completes a
    /// frame, so call it from the capture thread.
    pub fn push_input(&self, rate: u32, channels: u16, samples: &[f32]) {
        if rate == 0 || channels == 0 {
            return;
        }
        let gain = f32::from_bits(self.gain.load(Ordering::Relaxed));
        let open = self.transmit.load(Ordering::Relaxed) && !self.muted.load(Ordering::Relaxed);
        let mut packets = Vec::new();
        {
            let mut e = lock(&self.encoding);
            let step = f64::from(rate) / f64::from(RATE);
            let ch = usize::from(channels);
            // Linear resampling of the mono mix: speech needs no more.
            let mono = samples
                .chunks_exact(ch)
                .map(|f| f.iter().sum::<f32>() / ch as f32 * gain);
            let mut input: Vec<f32> = mono.collect();
            if !open {
                // A closed gate drops the audio and what was half a frame.
                e.pending.clear();
                e.open_for = 0;
                e.phase = 0.0;
                if let Some(l) = input.last() {
                    e.last = *l;
                }
                input.clear();
            }
            let mut pos = e.phase;
            // Position `pos` is measured from the sample before `input[0]` (`e.last`).
            while (pos as usize) < input.len() {
                let i = pos as usize;
                let a = if i == 0 { e.last } else { input[i - 1] };
                let b = input[i];
                let f = (pos - i as f64) as f32;
                e.pending.push(a + (b - a) * f);
                pos += step;
            }
            if let Some(l) = input.last() {
                e.last = *l;
            }
            e.phase = pos - input.len() as f64;
            while e.pending.len() >= FRAME {
                let frame: Vec<f32> = e.pending.drain(..FRAME).collect();
                let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
                if rms >= GATE {
                    e.open_for = HANGOVER;
                    *lock(&self.last_local_voice) = Some(Instant::now());
                } else if e.open_for > 0 {
                    e.open_for -= 1;
                } else {
                    continue;
                }
                if let Some(enc) = e.enc.as_mut()
                    && let Ok(p) = enc.encode(&frame)
                {
                    packets.push(p);
                }
            }
        }
        if packets.is_empty() {
            return;
        }
        let mut outbox = lock(&self.outbox);
        outbox.extend(packets);
        // A second and a half of speech at most (the host drains it every frame).
        while outbox.len() > MAX_OUTBOX {
            outbox.pop_front();
        }
    }

    /// An Opus packet from `peer`: decoded into its buffer.
    pub fn receive(&self, peer: PeerId, packet: &[u8]) {
        let mut remotes = lock(&self.remotes);
        let r = remotes.entry(peer).or_insert_with(Remote::new);
        let Some(dec) = r.dec.as_mut() else { return };
        let mut out = vec![0f32; opus::MAX_FRAME];
        let Ok(n) = dec.decode_float(packet, &mut out) else {
            return;
        };
        let loud = out[..n].iter().any(|s| s.abs() > GATE);
        if loud {
            r.last_voice = Some(Instant::now());
        }
        r.pcm.extend(&out[..n]);
        let extra = r.pcm.len().saturating_sub(MAX_BUFFERED);
        r.pcm.drain(..extra);
    }

    /// Takes up to `out.len()` samples (48 kHz mono) of `peer`'s voice, with its volume applied;
    /// the rest of `out` is left alone. Returns how many were written.
    pub fn read(&self, peer: PeerId, out: &mut [f32]) -> usize {
        let mut remotes = lock(&self.remotes);
        let Some(r) = remotes.get_mut(&peer) else {
            return 0;
        };
        let n = out.len().min(r.pcm.len());
        let gain = if r.muted { 0.0 } else { r.volume };
        for (o, s) in out.iter_mut().zip(r.pcm.drain(..n)) {
            *o = s * gain;
        }
        n
    }

    /// The speakers heard from so far (and not removed), in id order.
    pub fn speakers(&self) -> Vec<PeerId> {
        let mut v: Vec<PeerId> = lock(&self.remotes).keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Samples waiting for `peer`.
    pub fn buffered(&self, peer: PeerId) -> usize {
        lock(&self.remotes).get(&peer).map_or(0, |r| r.pcm.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, secs: f32, hz: f32, amp: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
    }

    /// Frequency of a mono 48 kHz signal by counting rising zero crossings.
    fn hz(x: &[f32]) -> f32 {
        let c = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        c as f32 / (x.len() as f32 / RATE as f32)
    }

    // M8-VOX-01
    #[test]
    fn a_microphone_sine_at_44100_comes_out_the_other_side_at_the_same_pitch() {
        let v = Voice::new().unwrap();
        // Stereo 44.1 kHz in chunks of the size a capture thread gives.
        let mono = sine(44_100, 1.0, 440.0, 0.5);
        let stereo: Vec<f32> = mono.iter().flat_map(|s| [*s, *s]).collect();
        for c in stereo.chunks(882) {
            v.push_input(44_100, 2, c);
        }
        let packets = v.take_outgoing();
        assert!((45..=51).contains(&packets.len()), "{}", packets.len());
        let listener = Voice::new().unwrap();
        // The mixer drains as packets arrive.
        let mut out = vec![0f32; RATE as usize];
        let mut n = 0;
        for p in &packets {
            listener.receive(7, p);
            n += listener.read(7, &mut out[n..]);
        }
        assert!(n >= 40 * FRAME, "{n}");
        // Skip the codec's start-up.
        let f = hz(&out[4 * FRAME..n]);
        assert!((f - 440.0).abs() < 12.0, "{f} Hz");
        assert!(listener.speaking(Some(7)));
    }

    // M8-VOX-02
    #[test]
    fn silence_is_not_sent_and_the_gate_hangs_on_for_a_few_frames() {
        let v = Voice::new().unwrap();
        v.push_input(48_000, 1, &vec![0.0; 48_000]);
        assert!(v.take_outgoing().is_empty());
        v.push_input(48_000, 1, &sine(48_000, 0.2, 300.0, 0.5));
        let spoken = v.take_outgoing().len();
        assert_eq!(spoken, 10);
        v.push_input(48_000, 1, &vec![0.0; 48_000]);
        assert_eq!(v.take_outgoing().len(), HANGOVER as usize);
        assert!(!v.speaking(Some(3)));
    }

    // M8-VOX-03
    #[test]
    fn push_to_talk_and_mute_send_nothing_and_resume_cleanly() {
        let v = Voice::new().unwrap();
        let s = sine(48_000, 0.2, 300.0, 0.5);
        v.set_transmit(false);
        v.push_input(48_000, 1, &s);
        assert!(v.take_outgoing().is_empty());
        v.set_transmit(true);
        v.set_muted(true);
        v.push_input(48_000, 1, &s);
        assert!(v.take_outgoing().is_empty());
        v.set_muted(false);
        v.push_input(48_000, 1, &s);
        assert_eq!(v.take_outgoing().len(), 10);
        assert!(v.speaking(None));
    }

    // M8-VOX-04
    #[test]
    fn a_peers_volume_and_mute_apply_when_read_and_the_buffer_is_bounded() {
        let v = Voice::new().unwrap();
        v.push_input(48_000, 1, &sine(48_000, 0.4, 300.0, 0.5));
        let packets = v.take_outgoing();
        let l = Voice::new().unwrap();
        for p in &packets {
            l.receive(2, p);
        }
        let mut a = vec![0f32; 4800];
        l.read(2, &mut a);
        let peak = |x: &[f32]| x.iter().fold(0f32, |m, s| m.max(s.abs()));
        l.set_volume(2, 0.5);
        for p in &packets {
            l.receive(2, p);
        }
        let mut b = vec![0f32; 4800];
        l.read(2, &mut b);
        assert!(peak(&b) < peak(&a) * 0.75, "{} {}", peak(&b), peak(&a));
        l.set_peer_muted(2, true);
        for p in &packets {
            l.receive(2, p);
        }
        let mut c = vec![1f32; 4800];
        l.read(2, &mut c);
        assert!(peak(&c) == 0.0);
        // Never drained: no more than half a second is kept.
        for _ in 0..10 {
            for p in &packets {
                l.receive(2, p);
            }
        }
        assert!(l.buffered(2) <= MAX_BUFFERED);
        l.remove_peer(2);
        assert_eq!(l.buffered(2), 0);
    }

    // M8-VOX-05
    #[test]
    fn a_garbled_packet_is_ignored_and_the_input_gain_scales_the_signal() {
        let l = Voice::new().unwrap();
        l.receive(1, &[0xff, 0x00, 0x13]);
        let v = Voice::new().unwrap();
        v.set_input_gain(0.0);
        v.push_input(48_000, 1, &sine(48_000, 0.2, 300.0, 0.5));
        assert!(v.take_outgoing().is_empty(), "gain 0 is silence");
    }
}
