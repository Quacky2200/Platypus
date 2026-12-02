// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Synthesises the music example's stems and its boom (CC0): plain Rust, no crates.
//!
//!     rustc -O tools/make_stems.rs -o make_stems.exe && ./make_stems.exe assets/music
//!
//! Both sections are at 120 beats a minute in A minor. "explore" is four bars (Am F C G) of
//! pads, bass, an arpeggio and light drums; "fight" is two bars (Am, F G) of stabs, a driving
//! bass, a lead and a full kit. Each stem is mixed into a buffer exactly one loop long, notes
//! ringing past the end wrapping round to the start, so it loops without a click.

use std::f32::consts::TAU;
use std::fs;
use std::path::Path;

const RATE: u32 = 16_000;
const BEAT: f32 = 0.5; // 120 bpm

struct Loop {
    samples: Vec<f32>,
}

impl Loop {
    fn bars(bars: u32) -> Loop {
        let n = (bars as f32 * 4.0 * BEAT * RATE as f32) as usize;
        Loop { samples: vec![0.0; n] }
    }

    /// Adds `f(t)` for `seconds` from beat `at`, wrapping past the end.
    fn add(&mut self, at: f32, seconds: f32, f: impl Fn(f32) -> f32) {
        let start = (at * BEAT * RATE as f32) as usize;
        let len = self.samples.len();
        for i in 0..(seconds * RATE as f32) as usize {
            self.samples[(start + i) % len] += f(i as f32 / RATE as f32);
        }
    }

    fn write(&self, path: &Path, gain: f32) {
        let mut out = Vec::with_capacity(44 + self.samples.len() * 2);
        let data = (self.samples.len() * 2) as u32;
        out.extend(b"RIFF");
        out.extend((36 + data).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes()); // PCM
        out.extend(1u16.to_le_bytes()); // mono
        out.extend(RATE.to_le_bytes());
        out.extend((RATE * 2).to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(data.to_le_bytes());
        for s in &self.samples {
            let v = (s * gain).clamp(-1.0, 1.0);
            out.extend(((v * 32767.0) as i16).to_le_bytes());
        }
        fs::write(path, out).expect("write a stem");
    }
}

/// A note's frequency: semitones from A4.
fn hz(semitones: i32) -> f32 {
    440.0 * 2f32.powf(semitones as f32 / 12.0)
}

/// A rough saw from its first harmonics (no aliasing at 16 kHz).
fn saw(f: f32, t: f32) -> f32 {
    let mut s = 0.0;
    let mut k = 1;
    while k <= 12 && f * k as f32 <= 6_000.0 {
        s += (TAU * f * k as f32 * t).sin() / k as f32;
        k += 1;
    }
    s * 0.6
}

fn tri(f: f32, t: f32) -> f32 {
    let p = (f * t).fract();
    4.0 * (p - 0.5).abs() - 1.0
}

/// Attack, then an exponential decay.
fn env(t: f32, attack: f32, decay: f32) -> f32 {
    if t < attack {
        t / attack
    } else {
        (-(t - attack) / decay).exp()
    }
}

/// A slow swell up and down over `len` seconds (pads).
fn swell(t: f32, len: f32) -> f32 {
    let a = (t / 0.4).min(1.0);
    let r = ((len - t) / 0.6).clamp(0.0, 1.0);
    a * r
}

/// Deterministic noise.
struct Noise(u32);

impl Noise {
    fn at(&self, i: u32) -> f32 {
        let mut x = i.wrapping_mul(747_796_405).wrapping_add(self.0);
        x ^= x >> 13;
        x = x.wrapping_mul(1_274_126_177);
        x ^= x >> 16;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    fn sample(&self, t: f32) -> f32 {
        self.at((t * RATE as f32) as u32)
    }
}

fn kick(t: f32) -> f32 {
    let f = 45.0 + 90.0 * (-t / 0.04).exp();
    (TAU * f * t).sin() * env(t, 0.002, 0.18)
}

fn hat(n: &Noise, t: f32) -> f32 {
    // Noise minus a smoothed copy of itself: the highs.
    let s = n.sample(t) - 0.5 * (n.sample(t - 1.0 / RATE as f32) + n.sample(t + 1.0 / RATE as f32));
    s * env(t, 0.001, 0.03)
}

fn snare(n: &Noise, t: f32) -> f32 {
    (n.sample(t) * 0.8 + (TAU * 185.0 * t).sin() * 0.5) * env(t, 0.001, 0.09)
}

/// Chord tones (semitones from A4) of A minor, F, C and G, low.
const AM: [i32; 3] = [-12, -9, -5];
const F: [i32; 3] = [-16, -12, -9];
const C: [i32; 3] = [-21, -17, -14];
const G: [i32; 3] = [-14, -10, -7];

fn explore(dir: &Path) {
    let chords = [AM, F, C, G];
    let mut pads = Loop::bars(4);
    let mut bass = Loop::bars(4);
    let mut arp = Loop::bars(4);
    let mut drums = Loop::bars(4);
    let noise = Noise(7);
    for (bar, chord) in chords.iter().enumerate() {
        let at = bar as f32 * 4.0;
        for (i, &n) in chord.iter().enumerate() {
            let f = hz(n);
            let detune = 1.0 + 0.004 * (i as f32 - 1.0);
            pads.add(at, 2.4, move |t| {
                (saw(f, t) * 0.5 + saw(f * detune * 1.003, t) * 0.5) * swell(t, 2.4) * 0.22
            });
        }
        let root = hz(chord[0] - 12);
        for half in 0..2 {
            bass.add(at + half as f32 * 2.0, 1.2, move |t| {
                ((TAU * root * t).sin() + 0.3 * saw(root, t)) * env(t, 0.005, 0.5) * 0.6
            });
        }
        for step in 0..8 {
            let n = chord[step % 3] + 12 + if step >= 4 { 12 } else { 0 };
            let f = hz(n);
            arp.add(at + step as f32 * 0.5, 0.45, move |t| tri(f, t) * env(t, 0.003, 0.12) * 0.35);
        }
        for beat in [0.0, 2.0] {
            drums.add(at + beat, 0.4, |t| kick(t) * 0.7);
        }
        for step in 0..4 {
            let n = &noise;
            drums.add(at + step as f32 + 0.5, 0.1, |t| hat(n, t) * 0.25);
        }
    }
    pads.write(&dir.join("explore-pads.wav"), 1.0);
    bass.write(&dir.join("explore-bass.wav"), 1.0);
    arp.write(&dir.join("explore-arp.wav"), 1.0);
    drums.write(&dir.join("explore-drums.wav"), 1.0);
}

fn fight(dir: &Path) {
    // Am for a bar, then F and G for two beats each.
    let chords = [(0.0, 4.0, AM), (4.0, 2.0, F), (6.0, 2.0, G)];
    let mut stabs = Loop::bars(2);
    let mut bass = Loop::bars(2);
    let mut lead = Loop::bars(2);
    let mut drums = Loop::bars(2);
    let noise = Noise(11);
    for &(at, beats, chord) in &chords {
        let root = hz(chord[0] - 12);
        let mut b = 0.0;
        while b < beats {
            stabs.add(at + b + 0.5, 0.3, move |t| {
                chord.iter().map(|&n| saw(hz(n + 12), t)).sum::<f32>() * env(t, 0.004, 0.08) * 0.18
            });
            for e in [0.0, 0.5] {
                bass.add(at + b + e, 0.25, move |t| saw(root, t) * env(t, 0.003, 0.12) * 0.55);
            }
            b += 1.0;
        }
    }
    // The lead: a two-bar phrase in eighths (semitones from A4; 99 rests).
    let phrase = [0, 3, 7, 3, 10, 7, 3, 99, -4, 0, 3, 0, -2, 2, 5, 2];
    for (i, &n) in phrase.iter().enumerate() {
        if n == 99 {
            continue;
        }
        let f = hz(n);
        lead.add(i as f32 * 0.5, 0.3, move |t| {
            let vibrato = 1.0 + 0.006 * (TAU * 5.5 * t).sin();
            saw(f * vibrato, t) * env(t, 0.01, 0.2) * 0.3
        });
    }
    for beat in 0..8 {
        let at = beat as f32;
        drums.add(at, 0.4, |t| kick(t) * 0.8);
        if beat % 2 == 1 {
            let n = &noise;
            drums.add(at, 0.3, |t| snare(n, t) * 0.5);
        }
        for q in 0..4 {
            let n = &noise;
            let accent = if q == 2 { 0.3 } else { 0.18 };
            drums.add(at + q as f32 * 0.25, 0.06, move |t| hat(n, t) * accent);
        }
    }
    stabs.write(&dir.join("fight-stabs.wav"), 1.0);
    bass.write(&dir.join("fight-bass.wav"), 1.0);
    lead.write(&dir.join("fight-lead.wav"), 1.0);
    drums.write(&dir.join("fight-drums.wav"), 1.0);
}

/// An explosion: a thump and a burst of darkening noise, loud on purpose (the limiter's job).
fn boom(dir: &Path) {
    let n = (1.4 * RATE as f32) as usize;
    let noise = Noise(3);
    let mut low = 0.0f32;
    let samples = (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            // A one-pole low-pass closing over time.
            let k = 0.5 * (-t / 0.25).exp() + 0.02;
            low += k * (noise.at(i as u32) - low);
            let thump = (TAU * (38.0 + 60.0 * (-t / 0.05).exp()) * t).sin() * env(t, 0.002, 0.35);
            (low * 2.2 * env(t, 0.003, 0.4) + thump * 0.9).clamp(-1.0, 1.0)
        })
        .collect();
    Loop { samples }.write(&dir.join("boom.wav"), 0.95);
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "assets/music".into());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).expect("the output folder");
    explore(dir);
    fight(dir);
    boom(dir);
    println!("stems written to {}", dir.display());
}
