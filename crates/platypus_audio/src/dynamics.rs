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

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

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
    /// How far the last block was turned down (dB, 0 or less), makeup left out.
    reduction: F32,
}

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

    /// The limiter at `ceiling_db` (0 is full scale), letting go over `release` seconds;
    /// `None` turns it off.
    pub fn set_limiter(&self, ceiling_db: Option<f32>, release: f32) {
        let s = &self.0;
        if let Some(c) = ceiling_db {
            s.ceiling.set(c.min(0.0));
            s.limiter_release.set(release.max(0.001));
        }
        s.limiter.store(ceiling_db.is_some(), Ordering::Relaxed);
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
            reduction: F32::default(),
        });
        let effect = Dynamics {
            shared: shared.clone(),
            envelope: 0.0,
            limit_gain: 1.0,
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

impl Effect for Dynamics {
    fn process(&mut self, input: &mut [Frame], dt: f64, _info: &Info) {
        let s = &self.shared;
        let ratio = s.ratio.get();
        let limiter = s.limiter.load(Ordering::Relaxed);
        let makeup = s.makeup.get();
        if !limiter {
            self.limit_gain = 1.0;
        }
        if ratio <= 1.0 {
            self.envelope = 0.0;
        }
        if ratio <= 1.0 && !limiter && makeup == 0.0 {
            // Off: nothing to do.
            s.reduction.set(0.0);
            return;
        }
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
            let mut gain = comp * makeup;
            if limiter {
                // Down at once (nothing gets past the ceiling), back up slowly.
                let level = peak * gain;
                let wanted = if level > ceiling {
                    ceiling / level
                } else {
                    1.0
                };
                self.limit_gain = if wanted < self.limit_gain {
                    wanted
                } else {
                    wanted + let_go * (self.limit_gain - wanted)
                };
                gain *= self.limit_gain;
            }
            lowest = lowest.min(comp * self.limit_gain);
            frame.left *= gain;
            frame.right *= gain;
        }
        s.reduction.set(20.0 * lowest.max(1e-6).log10());
    }
}
