// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Texture streaming (`M11-TEX-*`, Unity's mipmap streaming): with it on, a texture keeps only
//! the mip levels its draws need on the GPU. Each frame every mesh drawing a texture says how
//! many pixels it covers ([`wanted_level`]); the texture wants the finest level any draw asked
//! for. The levels kept fit a memory budget: when they don't, the textures holding the most
//! memory give up their finest level first, those no camera saw before those in view. Changes go
//! up a few megabytes a frame, drops first. The full mip chain stays in system memory
//! (`source`), so a level comes back without reading the file again.
//!
//! A texture starts small (its level no wider than [`START_SIZE`]) and sharpens once something
//! draws it near enough.
//!
//! A texture whose host gave a [`TextureSource`] that reads levels alone (a cooked file) keeps
//! in memory only the levels on the GPU (`M11-TEX-04`): finer ones are let go when they leave
//! the GPU and read back on a worker when a draw asks for them, the texture sharpening when they
//! arrive. And a texture loaded while streaming was off starts streaming when it is switched on,
//! its chain made again on a worker from its source.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use platypus_core::glam::Vec3;
use platypus_jobs::Background;

use super::texture::{CookedTexture, TexelFormat};
use super::{MeshInstance, WorldCamera, WorldTexture};

/// Where a file texture can be made again, given by the host with the texture.
pub trait TextureSource: Send + Sync {
    /// The whole texture again (its cooked copy read, or its file decoded); `None` when that
    /// fails now. Runs on a worker.
    fn load(&self) -> Option<CookedTexture>;
    /// Level `level` read alone (from a cooked file), or `None` when it can't be. Runs on a
    /// worker.
    fn level(&self, level: u32) -> Option<Vec<u8>>;
    /// Whether [`TextureSource::level`] works: only then are levels let go from memory.
    fn reads_levels(&self) -> bool;
}

/// The widest level a texture starts with, before any draw has asked for more.
pub const START_SIZE: u32 = 64;

/// Bytes of levels uploaded in one frame (one change always goes, however big).
pub const UPLOAD_PER_FRAME: u64 = 16 << 20;

/// Frames a texture counts as seen after a draw last asked for it.
const SEEN_FRAMES: u64 = 30;

/// Frames between workings-out of the levels.
pub const EVERY: u64 = 4;

struct Streamed {
    /// Its chain; levels finer than `held` are empty (let go).
    source: Arc<CookedTexture>,
    /// Each level's bytes (kept when a level is let go).
    sizes: Vec<u64>,
    /// The finest level in memory (every coarser one is too).
    held: u32,
    /// Where let-go levels are read back from (`None`: the whole chain stays in memory).
    reader: Option<Arc<dyn TextureSource>>,
    /// Levels being read back.
    reading: bool,
    /// The finest level on the GPU now.
    resident: u32,
    /// The finest level a draw asked for this frame.
    wanted: Option<u32>,
    /// The last frame a draw asked for it.
    seen: u64,
}

impl Streamed {
    fn levels(&self) -> u32 {
        self.sizes.len() as u32
    }

    /// Lets go of the levels finer than `top` (only with a reader to read them back).
    fn let_go(&mut self, top: u32) {
        if self.reader.is_none() || top <= self.held {
            return;
        }
        let chain = Arc::make_mut(&mut self.source);
        for m in &mut chain.mips[self.held as usize..top as usize] {
            *m = Vec::new();
        }
        self.held = top;
    }

    /// Puts levels read back in, from `first` down to `held`.
    fn take_back(&mut self, first: u32, levels: Vec<Vec<u8>>) {
        let ok = first + levels.len() as u32 == self.held
            && levels
                .iter()
                .zip(&self.sizes[first as usize..])
                .all(|(l, s)| l.len() as u64 == *s);
        if ok {
            let chain = Arc::make_mut(&mut self.source);
            for (i, l) in levels.into_iter().enumerate() {
                chain.mips[first as usize + i] = l;
            }
            self.held = first;
        }
    }

    /// The finest level the GPU can start a texture at: block-compressed textures need a base
    /// whose sides are whole blocks.
    fn coarsest(&self) -> u32 {
        let mut last = self.levels().saturating_sub(1);
        if self.source.format != TexelFormat::Rgba8 {
            while last > 0
                && !((self.source.width >> last).is_multiple_of(4)
                    && (self.source.height >> last).is_multiple_of(4))
            {
                last -= 1;
            }
        }
        last
    }

    /// Bytes of the levels from `top` down.
    fn bytes_from(&self, top: u32) -> u64 {
        self.sizes[top as usize..].iter().sum()
    }

    /// The level a new texture starts at.
    fn start(&self) -> u32 {
        let mut top = 0;
        while top < self.coarsest()
            && (self.source.width.max(self.source.height) >> top) > START_SIZE
        {
            top += 1;
        }
        top
    }
}

/// What streaming keeps: totals for `RenderStats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamingStats {
    pub textures: usize,
    /// Bytes of levels on the GPU.
    pub resident: u64,
    /// Bytes the draws asked for (the budget may keep less).
    pub wanted: u64,
    /// Bytes of levels in system memory.
    pub held: u64,
}

/// Levels read back: (texture, first level, the levels from it down to what was held).
type Read = (u32, u32, Option<Vec<Vec<u8>>>);

#[derive(Default)]
pub struct Streaming {
    textures: HashMap<u32, Streamed>,
    frame: u64,
    reads: Background<Read>,
    /// Chains being made again for textures loaded before streaming was on.
    loads: Background<(u32, Option<CookedTexture>)>,
    loading: HashSet<u32>,
    /// Reads and loads finish at once, in turn (screenshot and bench runs: the same frames
    /// every time).
    pub blocking: bool,
}

impl Streaming {
    /// Streams texture `id` from its full chain; the level to upload first. With a `reader`
    /// that reads levels alone, the levels finer than that are let go from memory.
    pub fn add(
        &mut self,
        id: u32,
        source: Arc<CookedTexture>,
        reader: Option<Arc<dyn TextureSource>>,
    ) -> u32 {
        let sizes = source.mips.iter().map(|m| m.len() as u64).collect();
        let mut s = Streamed {
            source,
            sizes,
            held: 0,
            reader: reader.filter(|r| r.reads_levels()),
            reading: false,
            resident: 0,
            wanted: None,
            seen: 0,
        };
        s.resident = s.start();
        s.let_go(s.resident);
        let top = s.resident;
        self.textures.insert(id, s);
        self.loading.remove(&id);
        top
    }

    pub fn remove(&mut self, id: u32) {
        self.textures.remove(&id);
        self.loading.remove(&id);
    }

    /// Starts making texture `id`'s chain again from `source` (it loaded while streaming was
    /// off), unless that is under way.
    pub fn load_again(&mut self, id: u32, source: Arc<dyn TextureSource>) {
        if self.textures.contains_key(&id) || !self.loading.insert(id) {
            return;
        }
        self.loads.spawn(move || (id, source.load()));
    }

    /// Chains made again since the last call: (texture, chain) for those still wanted.
    pub fn loaded_again(&mut self) -> Vec<(u32, CookedTexture)> {
        let done = if self.blocking {
            self.loads.wait_all()
        } else {
            self.loads.take_finished()
        };
        let mut out = Vec::new();
        for (id, chain) in done.into_iter().filter_map(|(_, r)| r.ok()) {
            if self.loading.remove(&id)
                && let Some(chain) = chain
            {
                out.push((id, chain));
            }
        }
        out
    }

    /// Takes the levels read back since the last call.
    fn take_reads(&mut self) {
        let done = if self.blocking {
            self.reads.wait_all()
        } else {
            self.reads.take_finished()
        };
        for (id, first, levels) in done.into_iter().filter_map(|(_, r)| r.ok()) {
            let Some(s) = self.textures.get_mut(&id) else {
                continue;
            };
            s.reading = false;
            if let Some(levels) = levels {
                s.take_back(first, levels);
            }
        }
    }

    /// Starts reading back the levels from `first` to what texture `id` holds.
    fn read_back(&mut self, id: u32, first: u32) {
        let Some(s) = self.textures.get_mut(&id) else {
            return;
        };
        let Some(reader) = s.reader.clone().filter(|_| !s.reading && first < s.held) else {
            return;
        };
        s.reading = true;
        let held = s.held;
        self.reads.spawn(move || {
            let levels = (first..held)
                .map(|l| reader.level(l))
                .collect::<Option<Vec<_>>>();
            (id, first, levels)
        });
    }

    pub fn contains(&self, id: u32) -> bool {
        self.textures.contains_key(&id)
    }

    pub fn source(&self, id: u32) -> Option<Arc<CookedTexture>> {
        self.textures.get(&id).map(|s| s.source.clone())
    }

    /// A streamed texture's widest side in texels (`None` when it doesn't stream).
    pub fn size(&self, id: u32) -> Option<u32> {
        self.textures
            .get(&id)
            .map(|s| s.source.width.max(s.source.height))
    }

    /// Whether this frame works out the levels again: every [`EVERY`]th frame (the draws'
    /// sizes change slowly, and the work is a walk over every mesh).
    pub fn due(&self) -> bool {
        // The first frame is one of them: a new world asks at once.
        self.frame % EVERY == 1 % EVERY
    }

    /// Streaming switched off: the textures not whole on the GPU, which go back whole. Their
    /// chains stay, so switching it on again streams them as before.
    pub fn whole(&mut self) -> Vec<u32> {
        let mut out = Vec::new();
        for (&id, s) in self.textures.iter_mut() {
            // Let-go levels come back at once (switching off is rare, and the frame needs them).
            if s.held > 0
                && let Some(reader) = s.reader.clone()
                && let Some(levels) = (0..s.held).map(|l| reader.level(l)).collect()
            {
                s.take_back(0, levels);
            }
            if s.held > 0 {
                // Unreadable now: it stays at what it holds.
                continue;
            }
            if s.resident != 0 {
                s.resident = 0;
                out.push(id);
            }
        }
        out
    }

    /// A new frame: the draws' wishes start over.
    pub fn begin_frame(&mut self) {
        for s in self.textures.values_mut() {
            s.wanted = None;
        }
    }

    /// A frame passed.
    pub fn tick(&mut self) {
        self.frame += 1;
    }

    /// A draw of texture `id` needs level `level` (finer wins).
    pub fn want(&mut self, id: u32, level: u32) {
        let frame = self.frame;
        if let Some(s) = self.textures.get_mut(&id) {
            let level = level.min(s.coarsest());
            s.wanted = Some(s.wanted.map_or(level, |w| w.min(level)));
            s.seen = frame;
        }
    }

    /// The levels to change this frame, as (texture, new finest level), under `budget` bytes:
    /// drops (freeing memory) first, then sharpenings, at most [`UPLOAD_PER_FRAME`] of them.
    pub fn plan(&mut self, budget: u64) -> Vec<(u32, u32)> {
        self.take_reads();
        let frame = self.frame;
        // What each texture would keep: what it was asked for, or (unseen) what it has.
        let mut target: Vec<(u32, u32)> = self
            .textures
            .iter()
            .map(|(&id, s)| (id, s.wanted.unwrap_or(s.resident)))
            .collect();
        target.sort_unstable();
        let total = |t: &[(u32, u32)], tex: &HashMap<u32, Streamed>| -> u64 {
            t.iter().map(|&(id, top)| tex[&id].bytes_from(top)).sum()
        };
        let mut sum = total(&target, &self.textures);
        // Over budget: the biggest give up a level, the unseen before the seen.
        while sum > budget {
            let pick = target
                .iter()
                .enumerate()
                .filter(|(_, (id, top))| *top < self.textures[id].coarsest())
                .max_by_key(|(_, (id, top))| {
                    let s = &self.textures[id];
                    let unseen = frame.saturating_sub(s.seen) > SEEN_FRAMES;
                    (unseen, s.bytes_from(*top))
                })
                .map(|(i, _)| i);
            let Some(i) = pick else {
                break;
            };
            let (id, top) = target[i];
            let s = &self.textures[&id];
            sum -= s.bytes_from(top) - s.bytes_from(top + 1);
            target[i].1 = top + 1;
        }
        // Levels not in memory are read back first: until they arrive, a texture stays at what
        // it holds.
        for &(id, top) in &target {
            if top < self.textures[&id].held {
                self.read_back(id, top);
            }
        }
        if self.blocking {
            // In turn: the reads land now and this frame sharpens with them.
            self.take_reads();
        }
        for (id, top) in &mut target {
            *top = (*top).max(self.textures[id].held);
        }
        // Drops first, then the sharpenings that ask least, within the frame's uploads.
        let mut changes: Vec<(u32, u32)> = target
            .into_iter()
            .filter(|&(id, top)| self.textures[&id].resident != top)
            .collect();
        changes.sort_by_key(|&(id, top)| {
            let s = &self.textures[&id];
            (top < s.resident, s.bytes_from(top))
        });
        let mut uploaded = 0u64;
        let mut out = Vec::new();
        for (id, top) in changes {
            let s = &self.textures[&id];
            let bytes = s.bytes_from(top);
            if top < s.resident && !out.is_empty() && uploaded + bytes > UPLOAD_PER_FRAME {
                continue;
            }
            uploaded += bytes;
            out.push((id, top));
        }
        for &(id, top) in &out {
            if let Some(s) = self.textures.get_mut(&id) {
                s.resident = top;
                // Levels that left the GPU leave memory too (when they can be read back).
                s.let_go(top);
            }
        }
        out
    }

    pub fn stats(&self) -> StreamingStats {
        StreamingStats {
            textures: self.textures.len(),
            resident: self
                .textures
                .values()
                .map(|s| s.bytes_from(s.resident))
                .sum(),
            wanted: self
                .textures
                .values()
                .map(|s| s.bytes_from(s.wanted.unwrap_or(s.resident)))
                .sum(),
            held: self.textures.values().map(|s| s.bytes_from(s.held)).sum(),
        }
    }
}

/// How many times a mesh's UV space fits in a metre of its own surface: the square root of its
/// triangles' area in UV over their area in model space (`M11-TEX-05`). 0 for a mesh without
/// area (it then counts as the texture once across its box, as before).
pub fn uv_density(positions: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> f32 {
    let (mut uv_area, mut area) = (0.0f64, 0.0f64);
    for t in indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (
            positions.get(t[0] as usize),
            positions.get(t[1] as usize),
            positions.get(t[2] as usize),
        ) else {
            continue;
        };
        let (Some(ua), Some(ub), Some(uc)) = (
            uvs.get(t[0] as usize),
            uvs.get(t[1] as usize),
            uvs.get(t[2] as usize),
        ) else {
            continue;
        };
        let (a, b, c) = (Vec3::from(*a), Vec3::from(*b), Vec3::from(*c));
        area += f64::from((b - a).cross(c - a).length()) * 0.5;
        let (e1, e2) = (
            [ub[0] - ua[0], ub[1] - ua[1]],
            [uc[0] - ua[0], uc[1] - ua[1]],
        );
        uv_area += f64::from((e1[0] * e2[1] - e1[1] * e2[0]).abs()) * 0.5;
    }
    if area <= 1e-12 || uv_area <= 0.0 {
        return 0.0;
    }
    (uv_area / area).sqrt() as f32
}

/// The kept textures (`WorldTexture::Asset`) a mesh draws: its main texture and its maps.
pub(super) fn mesh_textures(m: &MeshInstance) -> impl Iterator<Item = u32> + '_ {
    let maps = &m.maps;
    [
        m.texture,
        maps.normal,
        maps.metallic_gloss,
        maps.occlusion,
        maps.emission,
        maps.detail,
    ]
    .into_iter()
    .filter_map(|t| match t {
        Some(WorldTexture::Asset(id)) => Some(id),
        _ => None,
    })
}

/// About how many pixels tall a world box `lo`..`hi` shows in a view `height` pixels tall: its
/// diagonal stood across the view at its centre (`side` is across the camera's view). Infinite
/// when the camera is inside it or it straddles the camera's plane.
pub(super) fn screen_size(
    camera: &WorldCamera,
    lo: Vec3,
    hi: Vec3,
    side: Vec3,
    height: f32,
) -> f32 {
    let inside = camera.position.cmpge(lo).all() && camera.position.cmple(hi).all();
    if inside {
        return f32::INFINITY;
    }
    let centre = (lo + hi) * 0.5;
    let reach = (hi - lo).length();
    let a = camera.view_proj * centre.extend(1.0);
    let b = camera.view_proj * (centre + side * reach).extend(1.0);
    if a.w <= 1e-4 || b.w <= 1e-4 {
        return f32::INFINITY;
    }
    let (na, nb) = (a.truncate() / a.w, b.truncate() / b.w);
    (nb.truncate() - na.truncate()).length() * 0.5 * height
}

/// The level a texture `size` texels wide needs where it covers `pixels` on screen, repeated
/// `tiling` times across: the level whose texels are about one per pixel, `bias` levels finer
/// (negative: coarser).
pub fn wanted_level(size: u32, tiling: f32, pixels: f32, bias: f32) -> u32 {
    if pixels <= 0.0 || !pixels.is_finite() {
        return 0;
    }
    // Under 1: the draw shows part of the texture across its box (UV density), coarser texels do.
    let texels = size as f32 * tiling.max(1.0 / 256.0);
    let level = (texels / pixels).log2() - bias;
    if level.is_finite() && level > 0.0 {
        level.floor() as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextureFilter, TextureWrap};

    /// A square RGBA texture `size` wide with its full chain.
    fn texture(size: u32) -> Arc<CookedTexture> {
        let mut mips = Vec::new();
        let mut s = size;
        loop {
            mips.push(vec![0u8; (s * s * 4) as usize]);
            if s == 1 {
                break;
            }
            s /= 2;
        }
        Arc::new(CookedTexture {
            width: size,
            height: size,
            format: TexelFormat::Rgba8,
            srgb: true,
            mips,
            filter: TextureFilter::Bilinear,
            wrap: TextureWrap::Repeat,
            anisotropy: 1,
        })
    }

    // M11-TEX-01
    #[test]
    fn the_wanted_level_has_about_a_texel_a_pixel() {
        assert_eq!(wanted_level(1024, 1.0, 1024.0, 0.0), 0);
        assert_eq!(wanted_level(1024, 1.0, 256.0, 0.0), 2);
        assert_eq!(wanted_level(1024, 1.0, 10.0, 0.0), 6);
        assert_eq!(
            wanted_level(1024, 4.0, 256.0, 0.0),
            4,
            "tiled four times: finer texels"
        );
        assert_eq!(
            wanted_level(1024, 1.0, 256.0, 1.0),
            1,
            "a bias of one: a level finer"
        );
        assert_eq!(wanted_level(1024, 1.0, 0.0, 0.0), 0, "the camera inside it");
        assert_eq!(
            wanted_level(1024, 0.25, 64.0, 0.0),
            2,
            "a quarter of it across the box: coarser"
        );
    }

    /// A source reading levels of `chain`, counting reads.
    struct Chain(Arc<CookedTexture>, std::sync::atomic::AtomicUsize);

    impl TextureSource for Chain {
        fn load(&self) -> Option<CookedTexture> {
            Some((*self.0).clone())
        }
        fn level(&self, level: u32) -> Option<Vec<u8>> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.0.mips.get(level as usize).cloned()
        }
        fn reads_levels(&self) -> bool {
            true
        }
    }

    // M11-TEX-04
    #[test]
    fn levels_off_the_gpu_leave_memory_and_are_read_back_when_wanted() {
        let full = texture(1024);
        let whole: u64 = full.mips.iter().map(|m| m.len() as u64).sum();
        let source = Arc::new(Chain(full.clone(), Default::default()));
        let mut st = Streaming {
            blocking: true,
            ..Streaming::default()
        };
        let top = st.add(1, full.clone(), Some(source.clone()));
        assert_eq!(top, 4, "starts at 64 texels");
        let held = st.stats().held;
        assert!(
            held < whole / 100,
            "only the levels on the GPU: {held} of {whole}"
        );
        assert!(st.source(1).unwrap().mips[0].is_empty());
        // A draw wants it whole: the levels are read back, then go up.
        st.tick();
        st.begin_frame();
        st.want(1, 0);
        assert_eq!(st.plan(u64::MAX), [(1, 0)]);
        assert_eq!(st.source(1).unwrap().mips[0], full.mips[0]);
        assert_eq!(st.stats().held, whole);
        // Far away again: the fine levels leave the GPU and memory.
        st.tick();
        st.begin_frame();
        st.want(1, 6);
        assert_eq!(st.plan(u64::MAX), [(1, 6)]);
        assert!(st.stats().held < whole / 1000);
        // Switched off: back whole, read at once.
        assert_eq!(st.whole(), [1]);
        assert_eq!(st.stats().held, whole);
        // Without a reader the chain stays whole in memory.
        let mut st = Streaming::default();
        st.add(2, texture(1024), None);
        assert_eq!(st.stats().held, whole);
    }

    // M11-TEX-05
    #[test]
    fn uv_density_is_uv_area_over_surface_area_and_late_textures_load_again() {
        // A 2 m square mapped once: half the UV space a metre.
        let quad = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let idx = [0, 1, 2, 0, 2, 3];
        assert!((uv_density(&quad, &uvs, &idx) - 0.5).abs() < 1e-6);
        let tiled: Vec<[f32; 2]> = uvs.iter().map(|u| [u[0] * 4.0, u[1] * 4.0]).collect();
        assert!((uv_density(&quad, &tiled, &idx) - 2.0).abs() < 1e-6);
        assert_eq!(uv_density(&quad, &[[0.0, 0.0]; 4], &idx), 0.0);
        // A texture loaded before streaming was on: its chain is made again, then it streams.
        let mut st = Streaming {
            blocking: true,
            ..Streaming::default()
        };
        let source = Arc::new(Chain(texture(256), Default::default()));
        st.load_again(3, source.clone());
        st.load_again(3, source);
        let again = st.loaded_again();
        assert_eq!(again.len(), 1, "made once");
        assert_eq!(again[0].0, 3);
        assert!(st.loaded_again().is_empty());
    }

    // M11-TEX-02
    #[test]
    fn textures_start_small_sharpen_when_seen_and_fit_the_budget() {
        let mut st = Streaming::default();
        // 2048 wide (22 MB with its chain) starts at its 64 level (5).
        assert_eq!(st.add(1, texture(2048), None), 5);
        assert_eq!(st.add(2, texture(2048), None), 5);
        // Both drawn near: both want their finest level; plenty of budget.
        st.tick();
        st.begin_frame();
        st.want(1, 0);
        st.want(2, 3);
        st.want(2, 1);
        let plan = st.plan(64 << 20);
        assert_eq!(plan.len(), 1, "one big upload a frame: {plan:?}");
        let plan2 = {
            st.tick();
            st.begin_frame();
            st.want(1, 0);
            st.want(2, 1);
            st.plan(64 << 20)
        };
        let mut all: Vec<_> = plan.into_iter().chain(plan2).collect();
        all.sort_unstable();
        assert_eq!(all, [(1, 0), (2, 1)]);
        // A budget of about one whole texture: the biggest give up levels until it fits.
        st.tick();
        st.begin_frame();
        st.want(1, 0);
        st.want(2, 1);
        let budget = 24 << 20;
        st.plan(budget);
        let s = st.stats();
        assert!(s.resident <= budget, "{} over {budget}", s.resident);
        assert!(
            s.wanted > s.resident,
            "asked for more than the budget keeps"
        );
        // Out of view for a while, then a squeeze: the unseen one gives up first.
        for _ in 0..40 {
            st.tick();
            st.begin_frame();
            st.want(1, 0);
            st.plan(budget);
        }
        let (r1, r2) = (st.textures[&1].resident, st.textures[&2].resident);
        assert!(r1 < r2, "the seen texture keeps finer levels: {r1} vs {r2}");
    }
}
