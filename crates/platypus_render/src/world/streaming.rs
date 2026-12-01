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

use std::collections::HashMap;
use std::sync::Arc;

use platypus_core::glam::Vec3;

use super::texture::{CookedTexture, TexelFormat};
use super::{MeshInstance, WorldCamera, WorldTexture};

/// The widest level a texture starts with, before any draw has asked for more.
pub const START_SIZE: u32 = 64;

/// Bytes of levels uploaded in one frame (one change always goes, however big).
pub const UPLOAD_PER_FRAME: u64 = 16 << 20;

/// Frames a texture counts as seen after a draw last asked for it.
const SEEN_FRAMES: u64 = 30;

/// Frames between workings-out of the levels.
pub const EVERY: u64 = 4;

struct Streamed {
    source: Arc<CookedTexture>,
    /// The finest level on the GPU now.
    resident: u32,
    /// The finest level a draw asked for this frame.
    wanted: Option<u32>,
    /// The last frame a draw asked for it.
    seen: u64,
}

impl Streamed {
    fn levels(&self) -> u32 {
        self.source.mips.len() as u32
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
        self.source.mips[top as usize..]
            .iter()
            .map(|m| m.len() as u64)
            .sum()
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
}

#[derive(Default)]
pub struct Streaming {
    textures: HashMap<u32, Streamed>,
    frame: u64,
}

impl Streaming {
    /// Streams texture `id` from its full chain; the level to upload first.
    pub fn add(&mut self, id: u32, source: Arc<CookedTexture>) -> u32 {
        let mut s = Streamed {
            source,
            resident: 0,
            wanted: None,
            seen: 0,
        };
        s.resident = s.start();
        let top = s.resident;
        self.textures.insert(id, s);
        top
    }

    pub fn remove(&mut self, id: u32) {
        self.textures.remove(&id);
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
        }
    }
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
    let texels = size as f32 * tiling.max(1.0);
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
    }

    // M11-TEX-02
    #[test]
    fn textures_start_small_sharpen_when_seen_and_fit_the_budget() {
        let mut st = Streaming::default();
        // 2048 wide (22 MB with its chain) starts at its 64 level (5).
        assert_eq!(st.add(1, texture(2048)), 5);
        assert_eq!(st.add(2, texture(2048)), 5);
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
