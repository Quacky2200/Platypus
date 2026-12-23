// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A compressor and a brickwall limiter as one kira effect, last on every track with the full
//! effect chain (the master and buses made with effects). The compressor evens out a mix (dialogue
//! over music, a busy fight); the limiter keeps the sum under a ceiling, so a pile of explosions
//! never clips. Both look at the louder channel, so the stereo picture stays put. Kira has a
//! compressor, but it works on each channel alone, crossfades its mix by power and has no
//! limiter; this one also says how much it is turning the sound down, for meters.
//!
//! Settings cross to the audio thread through atomics: they take effect on the next block,
//! and the envelopes smooth the change.
//!
//! With a lookahead (`M11-DYN-03`) the limiter delays the track by that long and turns down ahead
//! of a peak: the gain is the smallest any frame in the window needs, averaged over the window, so
//! it slopes down before the peak arrives instead of clamping it at once (which distorts hard
//! transients), and still never lets a frame past the ceiling. Ducking (`M11-DYN-04`) turns a track
//! down while another track (its sidechain: dialogue under which the music dips) is louder than a
//! threshold, by the other's level as measured on its last block.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use kira::Frame;
use kira::effect::{Effect, EffectBuilder};
use kira::info::Info;

/// An `f32` shared between threads.
#[derive(Default)]
struct F32(AtomicU32);

impl F32 {
    fn new(v: f32) -> F32 {
        F32(AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

struct Shared {
    /// dB the compressor starts at.
    threshold: F32,
    /// 1 is off; 4 turns 4 dB over the threshold into 1.
    ratio: F32,
    attack: F32,
    release: F32,
    /// dB added after compressing.
    makeup: F32,
    limiter: AtomicBool,
    /// The limiter's ceiling, dB.
    ceiling: F32,
    limiter_release: F32,
    /// Seconds the limiter looks ahead (0: none).
    lookahead: F32,
    /// How far the last block was turned down (dB, 0 or less), makeup left out.
    reduction: F32,
    /// The loudest sample of the last block as it came in, dB: what a track ducking under this
    /// one listens to.
    level: F32,
    duck: Mutex<Option<Duck>>,
}

/// Turning a track down under another.
#[derive(Clone)]
struct Duck {
    source: Arc<Shared>,
    /// dB to turn down by (negative).
    amount: f32,
    /// The source's level, dB, above which it ducks.
    threshold: f32,
    attack: f32,
    release: f32,
}

/// The longest lookahead, seconds.
pub const MAX_LOOKAHEAD: f32 = 0.02;

/// The compressor's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compressor {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
    pub makeup_db: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Compressor {
            threshold_db: -18.0,
            ratio: 1.0,
            attack: 0.01,
            release: 0.15,
            makeup_db: 0.0,
        }
    }
}

/// Sets and reads a track's dynamics.
#[derive(Clone)]
pub struct DynamicsHandle(Arc<Shared>);

impl DynamicsHandle {
    pub fn set_compressor(&self, c: Compressor) {
        let s = &self.0;
        s.threshold.set(c.threshold_db.min(0.0));
        s.ratio.set(c.ratio.max(1.0));
        s.attack.set(c.attack.max(0.0));
        s.release.set(c.release.max(0.001));
        s.makeup.set(c.makeup_db.clamp(-24.0, 24.0));
    }

    /// The limiter at `ceiling_db` (0 is full scale), letting go over `release` seconds and
    /// looking `lookahead` seconds ahead (0: none; at most [`MAX_LOOKAHEAD`], and the track is
    /// that much late); `None` turns it off.
    pub fn set_limiter(&self, ceiling_db: Option<f32>, release: f32, lookahead: f32) {
        let s = &self.0;
        if let Some(c) = ceiling_db {
            s.ceiling.set(c.min(0.0));
            s.limiter_release.set(release.max(0.001));
            s.lookahead.set(lookahead.clamp(0.0, MAX_LOOKAHEAD));
        }
        s.limiter.store(ceiling_db.is_some(), Ordering::Relaxed);
    }

    /// Turns this track down by `amount_db` (a positive number of dB) while `source`'s level is
    /// over `threshold_db`, going down over `attack` and back over `release` seconds; `None` stops.
    pub fn set_duck(
        &self,
        source: Option<&DynamicsHandle>,
        amount_db: f32,
        threshold_db: f32,
        attack: f32,
        release: f32,
    ) {
        let duck = source.map(|s| Duck {
            source: s.0.clone(),
            amount: -amount_db.abs(),
            threshold: threshold_db.min(0.0),
            attack: attack.max(0.0),
            release: release.max(0.001),
        });
        *self.0.duck.lock().unwrap_or_else(|e| e.into_inner()) = duck;
    }

    /// The loudest sample of the last block as it came in, dB.
    pub fn level_db(&self) -> f32 {
        self.0.level.get()
    }

    /// How far the compressor and limiter turned the last block down, in dB (0 or less).
    pub fn reduction_db(&self) -> f32 {
        self.0.reduction.get()
    }
}

pub struct DynamicsBuilder;

impl EffectBuilder for DynamicsBuilder {
    type Handle = DynamicsHandle;

    fn build(self) -> (Box<dyn Effect>, DynamicsHandle) {
        let c = Compressor::default();
        let shared = Arc::new(Shared {
            threshold: F32::new(c.threshold_db),
            ratio: F32::new(c.ratio),
            attack: F32::new(c.attack),
            release: F32::new(c.release),
            makeup: F32::new(c.makeup_db),
            limiter: AtomicBool::new(false),
            ceiling: F32::new(0.0),
            limiter_release: F32::new(0.05),
            lookahead: F32::new(0.0),
            reduction: F32::default(),
            level: F32::new(-120.0),
            duck: Mutex::new(None),
        });
        // Room for the longest lookahead at 192 kHz, so the audio thread never allocates.
        let room = (MAX_LOOKAHEAD * 192_000.0) as usize + 2;
        let effect = Dynamics {
            shared: shared.clone(),
            envelope: 0.0,
            limit_gain: 1.0,
            duck: None,
            duck_db: 0.0,
            window: 0,
            delayed: VecDeque::with_capacity(room),
            mins: VecDeque::with_capacity(room),
            averaged: VecDeque::with_capacity(room),
            sum: 0.0,
            at: 0,
        };
        (Box::new(effect), DynamicsHandle(shared))
    }
}

struct Dynamics {
    shared: Arc<Shared>,
    /// dB over the threshold, smoothed.
    envelope: f32,
    /// The limiter's gain (1 lets everything through).
    limit_gain: f32,
    /// The ducking settings as last read (the lock is only tried, never waited on).
    duck: Option<Duck>,
    /// How far ducking turns it down now, dB.
    duck_db: f32,
    /// The lookahead in frames the buffers below are for (0: none).
    window: usize,
    /// Frames waiting out the lookahead.
    delayed: VecDeque<Frame>,
    /// The sliding minimum of the gain each frame needs: (frame number, gain), increasing.
    mins: VecDeque<(u64, f32)>,
    /// The last `window + 1` minimums, and their sum, for the average.
    averaged: VecDeque<f32>,
    sum: f32,
    /// Frames seen since the window was set.
    at: u64,
}

/// How much of the gap a one-pole follower keeps per frame for a time constant of `seconds`.
fn keep(seconds: f32, dt: f64) -> f32 {
    if seconds <= 0.0 {
        0.0
    } else {
        (-(dt as f32) / seconds).exp()
    }
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

impl Dynamics {
    /// Starts the lookahead over for `window` frames (the track goes silent for that long).
    fn set_window(&mut self, window: usize) {
        self.window = window;
        self.delayed.clear();
        self.mins.clear();
        self.averaged.clear();
        self.at = 0;
        self.delayed
            .extend(std::iter::repeat_n(Frame::ZERO, window));
        self.averaged.extend(std::iter::repeat_n(1.0, window));
        self.sum = window as f32;
    }

    /// The lookahead limiter's step for one frame `x` (compressed already) needing `wanted` gain
    /// (1 when under the ceiling): the delayed frame that comes out, and the gain it gets before
    /// the release smoothing.
    fn look_ahead(&mut self, x: Frame, wanted: f32) -> (Frame, f32) {
        let n = self.at;
        self.at += 1;
        // The smallest need over the last `window + 1` frames: the delayed frame's and every
        // frame after it.
        while self.mins.back().is_some_and(|m| m.1 >= wanted) {
            self.mins.pop_back();
        }
        self.mins.push_back((n, wanted));
        let window = self.window as u64;
        while self.mins.front().is_some_and(|m| m.0 + window < n) {
            self.mins.pop_front();
        }
        let min = self.mins.front().map_or(1.0, |m| m.1);
        // Each minimum in the window covers the frame coming out, so their average is no more
        // than it needs, and slopes down to it.
        self.averaged.push_back(min);
        self.sum += min;
        if self.averaged.len() > self.window + 1 {
            self.sum -= self.averaged.pop_front().unwrap_or(1.0);
        }
        let gain = self.sum / self.averaged.len() as f32;
        self.delayed.push_back(x);
        let out = self.delayed.pop_front().unwrap_or(Frame::ZERO);
        (out, gain.min(1.0))
    }
}

impl Effect for Dynamics {
    fn process(&mut self, input: &mut [Frame], dt: f64, _info: &Info) {
        let s = self.shared.clone();
        // What came in, for tracks ducking under this one.
        let peak_in = input
            .iter()
            .fold(0.0f32, |m, f| m.max(f.left.abs()).max(f.right.abs()));
        s.level.set(20.0 * peak_in.max(1e-6).log10());
        if let Ok(d) = s.duck.try_lock() {
            self.duck.clone_from(&d);
        }
        let ratio = s.ratio.get();
        let limiter = s.limiter.load(Ordering::Relaxed);
        let makeup = s.makeup.get();
        if !limiter {
            self.limit_gain = 1.0;
        }
        if ratio <= 1.0 {
            self.envelope = 0.0;
        }
        let window = if limiter {
            (f64::from(s.lookahead.get()) / dt).round() as usize
        } else {
            0
        };
        if window != self.window {
            self.set_window(window);
        }
        // How far ducking wants it down, by the sidechain's last block.
        let duck_target = self.duck.as_ref().map_or(0.0, |d| {
            if d.source.level.get() > d.threshold {
                d.amount
            } else {
                0.0
            }
        });
        let ducking = self.duck.is_some() || self.duck_db != 0.0;
        if ratio <= 1.0 && !limiter && makeup == 0.0 && !ducking {
            // Off: nothing to do.
            s.reduction.set(0.0);
            return;
        }
        let (duck_down, duck_up) = self.duck.as_ref().map_or((0.0, keep(0.1, dt)), |d| {
            (keep(d.attack, dt), keep(d.release, dt))
        });
        let threshold = s.threshold.get();
        let slope = 1.0 / ratio.max(1.0) - 1.0;
        let (attack, release) = (keep(s.attack.get(), dt), keep(s.release.get(), dt));
        let makeup = db_to_gain(makeup);
        let ceiling = db_to_gain(s.ceiling.get());
        let let_go = keep(s.limiter_release.get(), dt);
        let mut lowest = 1.0f32;
        for frame in input.iter_mut() {
            let peak = frame.left.abs().max(frame.right.abs());
            let mut comp = 1.0;
            if ratio > 1.0 {
                let over = (20.0 * peak.max(1e-9).log10() - threshold).max(0.0);
                let k = if over > self.envelope {
                    attack
                } else {
                    release
                };
                self.envelope = over + k * (self.envelope - over);
                comp = db_to_gain(self.envelope * slope);
            }
            let k = if duck_target < self.duck_db {
                duck_down
            } else {
                duck_up
            };
            self.duck_db = duck_target + k * (self.duck_db - duck_target);
            if duck_target == 0.0 && self.duck_db.abs() < 1e-4 {
                self.duck_db = 0.0;
            }
            let ducked = db_to_gain(self.duck_db);
            let gain = comp * makeup * ducked;
            let mut x = Frame {
                left: frame.left * gain,
                right: frame.right * gain,
            };
            if limiter {
                // What this frame needs to stay under the ceiling.
                let level = peak * gain;
                let mut wanted = if level > ceiling {
                    ceiling / level
                } else {
                    1.0
                };
                if self.window > 0 {
                    (x, wanted) = self.look_ahead(x, wanted);
                }
                // Down at once (nothing gets past the ceiling), back up slowly.
                self.limit_gain = if wanted < self.limit_gain {
                    wanted
                } else {
                    wanted + let_go * (self.limit_gain - wanted)
                };
                x.left *= self.limit_gain;
                x.right *= self.limit_gain;
            }
            lowest = lowest.min(comp * ducked * self.limit_gain);
            *frame = x;
        }
        s.reduction.set(20.0 * lowest.max(1e-6).log10());
    }
}
