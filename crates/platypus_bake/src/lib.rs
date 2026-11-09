// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The lighting bake. A grid of probes is filled by a CPU path tracer: each probe keeps an
//! *ambient cube*, six colours `F(d)`, one per axis direction, where `F(n)` is what the
//! renderer's diffuse term multiplies the surface colour by (`diffuse = albedo * F(n)`, the
//! same convention as its realtime lights: a light adds `color * max(n.l, 0) * falloff`, sky
//! light of colour `c` gives `c`). Light bounces off the baked triangles, so a red wall tints
//! the floor beside it, and the baked lights' shadows come from the same triangles.
//!
//! The renderer samples the grid in `world.wgsl` (`baked_ambient`); [`Baked::sample`] is the
//! same lookup on the CPU.

mod bvh;
mod rng;

pub use bvh::{Bvh, Hit, Tri};
use platypus_core::glam::Vec3;
use rng::Rng;

/// A light that is baked instead of drawn live. Colour is already multiplied by intensity,
/// in the renderer's units.
#[derive(Clone, Copy, Debug)]
pub struct BakeLight {
    pub kind: BakeKind,
    pub color: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub enum BakeKind {
    /// Shining along `direction`.
    Directional {
        direction: Vec3,
    },
    Point {
        position: Vec3,
        range: f32,
    },
    /// A cone: full inside `cos_inner`, nothing past `cos_outer` (cosines of half angles).
    Spot {
        position: Vec3,
        direction: Vec3,
        range: f32,
        cos_inner: f32,
        cos_outer: f32,
    },
}

/// What to bake and how finely.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The grid covers this box.
    pub min: Vec3,
    pub max: Vec3,
    /// Metres between probes.
    pub spacing: f32,
    /// Rays per cube face and probe (more is smoother noise, slower).
    pub samples: u32,
    /// How many times light may bounce (0: direct and sky light only).
    pub bounces: u32,
    /// Light from the sky for rays that leave the scene (linear).
    pub sky: [f32; 3],
    /// Worker threads (0: one per core, up to 4).
    pub threads: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            min: Vec3::splat(-10.0),
            max: Vec3::splat(10.0),
            spacing: 1.0,
            samples: 64,
            bounces: 2,
            sky: [0.0; 3],
            threads: 0,
        }
    }
}

/// The most probes in one bake, so a huge box with a tiny spacing fails instead of eating
/// the machine.
pub const MAX_PROBES: usize = 1 << 20;

/// The finished grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    pub min: Vec3,
    pub spacing: f32,
    /// Probes along x, y, z.
    pub dims: [u32; 3],
    /// Six colours per probe in x-fastest order: +x, -x, +y, -y, +z, -z.
    pub faces: Vec<[f32; 3]>,
}

/// The faces' directions.
pub const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

impl Baked {
    fn index(&self, x: u32, y: u32, z: u32) -> usize {
        (((z * self.dims[1] + y) * self.dims[0] + x) * 6) as usize
    }

    /// The far corner of the grid.
    pub fn max(&self) -> Vec3 {
        self.min
            + Vec3::new(
                (self.dims[0] - 1) as f32,
                (self.dims[1] - 1) as f32,
                (self.dims[2] - 1) as f32,
            ) * self.spacing
    }

    /// `F(n)` at `p`: the eight probes round it blended, each cube weighting its faces by
    /// the normal's squared components. Outside the grid the nearest probes are used.
    pub fn sample(&self, p: Vec3, n: Vec3) -> Vec3 {
        let g = ((p - self.min) / self.spacing).max(Vec3::ZERO);
        let top = Vec3::new(
            (self.dims[0] - 1) as f32,
            (self.dims[1] - 1) as f32,
            (self.dims[2] - 1) as f32,
        );
        let g = g.min(top);
        let (i, f) = (g.floor(), g.fract());
        let (x, y, z) = (i.x as u32, i.y as u32, i.z as u32);
        let w = n * n;
        let mut sum = Vec3::ZERO;
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let weight = (if dx == 1 { f.x } else { 1.0 - f.x })
                        * (if dy == 1 { f.y } else { 1.0 - f.y })
                        * (if dz == 1 { f.z } else { 1.0 - f.z });
                    if weight <= 0.0 {
                        continue;
                    }
                    let at = self.index(
                        (x + dx).min(self.dims[0] - 1),
                        (y + dy).min(self.dims[1] - 1),
                        (z + dz).min(self.dims[2] - 1),
                    );
                    let face = |k: usize| Vec3::from(self.faces[at + k]);
                    let cube = face(if n.x >= 0.0 { 0 } else { 1 }) * w.x
                        + face(if n.y >= 0.0 { 2 } else { 3 }) * w.y
                        + face(if n.z >= 0.0 { 4 } else { 5 }) * w.z;
                    sum += cube * weight;
                }
            }
        }
        sum
    }
}

/// Why a bake could not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BakeError {
    /// The box is empty or the spacing is not positive.
    BadBox,
    /// More than [`MAX_PROBES`] probes.
    TooManyProbes(usize),
}

impl std::fmt::Display for BakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BakeError::BadBox => write!(f, "the bake box is empty or its spacing is not positive"),
            BakeError::TooManyProbes(n) => {
                write!(
                    f,
                    "{n} probes is past the limit of {MAX_PROBES}: raise the spacing"
                )
            }
        }
    }
}

impl std::error::Error for BakeError {}

/// A path tracer over one scene and its lights.
struct Tracer<'a> {
    bvh: &'a Bvh,
    lights: &'a [BakeLight],
    sky: Vec3,
    bounces: u32,
}

impl Tracer<'_> {
    /// Light arriving at `p` (facing `n`) straight from the baked lights: what the renderer
    /// would add for them, with shadows from the triangles.
    fn direct(&self, p: Vec3, n: Vec3) -> Vec3 {
        let origin = p + n * 1e-3;
        let mut sum = Vec3::ZERO;
        for light in self.lights {
            let (l, dist, strength) = match light.kind {
                BakeKind::Directional { direction } => {
                    (-direction.normalize_or_zero(), f32::MAX, 1.0)
                }
                BakeKind::Point { position, range } => {
                    let to = position - p;
                    let d = to.length();
                    (to / d.max(1e-4), d, falloff(d, range))
                }
                BakeKind::Spot {
                    position,
                    direction,
                    range,
                    cos_inner,
                    cos_outer,
                } => {
                    let to = position - p;
                    let d = to.length();
                    let l = to / d.max(1e-4);
                    let c = (-l).dot(direction.normalize_or_zero());
                    (
                        l,
                        d,
                        falloff(d, range) * smoothstep(cos_outer, cos_inner, c),
                    )
                }
            };
            let ndl = n.dot(l);
            if ndl <= 0.0 || strength <= 0.0 {
                continue;
            }
            if self.bvh.occluded(origin, l, dist - 2e-3) {
                continue;
            }
            sum += Vec3::from(light.color) * (ndl * strength);
        }
        sum
    }

    /// Light coming back along the unit ray `o + t d`.
    fn radiance(&self, o: Vec3, d: Vec3, depth: u32, rng: &mut Rng) -> Vec3 {
        let Some(hit) = self.bvh.closest(o, d, f32::MAX) else {
            return self.sky;
        };
        let tri = &self.bvh.tris[hit.tri];
        let mut n = tri.normal();
        if n.dot(d) > 0.0 {
            n = -n;
        }
        let p = o + d * hit.t;
        let mut f = self.direct(p, n);
        if depth < self.bounces {
            let next = rng.cosine(n);
            f += self.radiance(p + n * 1e-3, next, depth + 1, rng);
        }
        Vec3::from(tri.emission) + Vec3::from(tri.albedo) * f
    }

    /// The six faces of the probe at `p`, and whether it lies inside geometry (most of its
    /// rays leave through the back of a triangle).
    fn probe(&self, p: Vec3, samples: u32, seed: u64) -> ([Vec3; 6], bool) {
        let mut rng = Rng::new(seed);
        let mut faces = [Vec3::ZERO; 6];
        let (mut back, mut total) = (0u32, 0u32);
        for (k, axis) in AXES.iter().enumerate() {
            let mut sum = Vec3::ZERO;
            for _ in 0..samples {
                let d = rng.cosine(*axis);
                if let Some(h) = self.bvh.closest(p, d, f32::MAX)
                    && self.bvh.tris[h.tri].normal().dot(d) > 0.0
                {
                    back += 1;
                }
                total += 1;
                sum += self.radiance(p, d, 0, &mut rng);
            }
            faces[k] = sum / samples.max(1) as f32 + self.direct(p, *axis);
        }
        (faces, back * 2 > total)
    }
}

/// The renderer's point and spot falloff (reaches zero at the range).
fn falloff(d: f32, range: f32) -> f32 {
    let x = (d / range.max(1e-4)).clamp(0.0, 1.0);
    let fade = 1.0 - x * x * x * x;
    fade * fade / (1.0 + d * d)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bakes the probe grid. `progress` is called with the share done (0 to 1) as rows finish.
pub fn bake(
    tris: Vec<Tri>,
    lights: &[BakeLight],
    settings: &Settings,
    progress: &(dyn Fn(f32) + Sync),
) -> Result<Baked, BakeError> {
    let size = settings.max - settings.min;
    // A flat or thin box is fine (one probe layer); a point or a negative one is not.
    if !(size.min_element() >= 0.0 && size.max_element() > 0.0 && settings.spacing > 0.0) {
        return Err(BakeError::BadBox);
    }
    let count = |extent: f32| (extent / settings.spacing).ceil() as usize + 1;
    let dims = [count(size.x), count(size.y), count(size.z)];
    let probes = dims[0] * dims[1] * dims[2];
    if probes > MAX_PROBES {
        return Err(BakeError::TooManyProbes(probes));
    }
    let bvh = Bvh::new(tris);
    let tracer = Tracer {
        bvh: &bvh,
        lights,
        sky: Vec3::from(settings.sky),
        bounces: settings.bounces,
    };
    let threads = match settings.threads {
        0 => std::thread::available_parallelism().map_or(1, |n| n.get().min(4)),
        n => n,
    };
    // Rows of x are the unit of work: workers take them in turn.
    let rows = dims[1] * dims[2];
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::<(usize, Vec<([Vec3; 6], bool)>)>::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let row = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if row >= rows {
                        break;
                    }
                    let (y, z) = (row % dims[1], row / dims[1]);
                    let cells: Vec<_> = (0..dims[0])
                        .map(|x| {
                            let p = settings.min
                                + Vec3::new(x as f32, y as f32, z as f32) * settings.spacing;
                            tracer.probe(p, settings.samples, (row * dims[0] + x) as u64 + 1)
                        })
                        .collect();
                    results.lock().expect("no panics").push((row, cells));
                    let finished = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    progress(finished as f32 / rows as f32);
                }
            });
        }
    });
    let mut faces = vec![[0.0f32; 3]; probes * 6];
    let mut inside = vec![false; probes];
    for (row, cells) in results.into_inner().expect("no panics") {
        for (x, (cube, buried)) in cells.into_iter().enumerate() {
            let probe = row * dims[0] + x;
            inside[probe] = buried;
            for (k, c) in cube.iter().enumerate() {
                faces[probe * 6 + k] = c.to_array();
            }
        }
    }
    let mut baked = Baked {
        min: settings.min,
        spacing: settings.spacing,
        dims: dims.map(|d| d as u32),
        faces,
    };
    fill_buried(&mut baked, &mut inside);
    Ok(baked)
}

/// Probes inside walls and furniture see nothing useful: they take the mean of the
/// probes round them that are in open air, spreading in until all are filled (or none
/// are, in a scene that is solid throughout).
fn fill_buried(baked: &mut Baked, inside: &mut [bool]) {
    let [nx, ny, nz] = baked.dims.map(|d| d as i64);
    for _ in 0..8 {
        if !inside.iter().any(|b| *b) {
            return;
        }
        let mut filled = Vec::new();
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let here = ((z * ny + y) * nx + x) as usize;
                    if !inside[here] {
                        continue;
                    }
                    let mut sum = [Vec3::ZERO; 6];
                    let mut n = 0;
                    for (dx, dy, dz) in neighbours() {
                        let (a, b, c) = (x + dx, y + dy, z + dz);
                        if a < 0 || b < 0 || c < 0 || a >= nx || b >= ny || c >= nz {
                            continue;
                        }
                        let there = ((c * ny + b) * nx + a) as usize;
                        if inside[there] {
                            continue;
                        }
                        for (k, s) in sum.iter_mut().enumerate() {
                            *s += Vec3::from(baked.faces[there * 6 + k]);
                        }
                        n += 1;
                    }
                    if n > 0 {
                        filled.push((here, sum.map(|s| (s / n as f32).to_array())));
                    }
                }
            }
        }
        if filled.is_empty() {
            return;
        }
        for (probe, cube) in filled {
            baked.faces[probe * 6..probe * 6 + 6].copy_from_slice(&cube);
            inside[probe] = false;
        }
    }
}

/// The 26 offsets to the cells round one.
fn neighbours() -> Vec<(i64, i64, i64)> {
    let mut all = Vec::with_capacity(26);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x, y, z) != (0, 0, 0) {
                    all.push((x, y, z));
                }
            }
        }
    }
    all
}

#[cfg(test)]
mod tests;
