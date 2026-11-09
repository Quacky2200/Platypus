// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A small deterministic random generator (PCG), so a bake gives the same probes each run.

use platypus_core::glam::Vec3;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xDA3E_39CB_94B9_5BDB);
        r.next();
        r
    }

    fn next(&mut self) -> u32 {
        let old = self.0;
        self.0 = old
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// In [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// A unit direction about `n`, with density proportional to the cosine from it.
    pub fn cosine(&mut self, n: Vec3) -> Vec3 {
        let (u, v) = (self.unit(), self.unit());
        let r = u.sqrt();
        let phi = std::f32::consts::TAU * v;
        let (x, y, z) = (r * phi.cos(), r * phi.sin(), (1.0 - u).max(0.0).sqrt());
        let helper = if n.x.abs() > 0.9 { Vec3::Y } else { Vec3::X };
        let t = n.cross(helper).normalize();
        let b = n.cross(t);
        (t * x + b * y + n * z).normalize()
    }
}
