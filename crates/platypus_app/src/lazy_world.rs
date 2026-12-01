// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The 3D world renderer, built on first use on the light path's wgpu fallback.
//!
//! `WorldRenderer::new` compiles the world shaders and pipelines, which costs the GPU driver
//! tens of MB even when a game is only UI. A UI-only game never has a camera or a mesh upload,
//! so it never asks for the renderer. When the host chose the world (`host::Choice::World`) the
//! renderer is built at once.
//!
//! When built, the pipelines the HDR picture is drawn with are built too (`warm_up`), and the
//! driver's pipeline cache is written to the player's data folder once the first frames have
//! built theirs, then again whenever more were built (`M11-PSO-*`).

use platypus_render::{Gpu, WorldRenderer};

/// Frames between looks at whether new pipelines were built since the cache was written.
const SAVE_EVERY: u64 = 300;

pub(crate) struct LazyWorld {
    inner: Option<WorldRenderer>,
    physical_units: bool,
    frames: u64,
    /// How many pipelines the cache file held when it was last written.
    saved: usize,
}

impl LazyWorld {
    pub(crate) fn new(gpu: &Gpu, physical_units: bool) -> Self {
        let mut world = Self {
            inner: None,
            physical_units,
            frames: 0,
            saved: 0,
        };
        if !super::host::ui_only() {
            world.get(gpu);
        }
        world
    }

    /// The renderer, built now if it wasn't yet.
    pub(crate) fn get(&mut self, gpu: &Gpu) -> &mut WorldRenderer {
        let physical_units = self.physical_units;
        self.inner.get_or_insert_with(|| {
            let mut world = WorldRenderer::new(gpu);
            world.physical_units = physical_units;
            if physical_units {
                tracing::info!("real-world light units");
            }
            world.warm_up(gpu, platypus_render::world::bloom::HDR_FORMAT, 1);
            world
        })
    }

    /// The renderer when `needed` or when it exists already; `None` while it's not wanted.
    pub(crate) fn ensure(&mut self, gpu: &Gpu, needed: bool) -> Option<&mut WorldRenderer> {
        (needed || self.inner.is_some()).then(|| self.get(gpu))
    }

    /// The renderer if it exists.
    pub(crate) fn built(&mut self) -> Option<&mut WorldRenderer> {
        self.inner.as_mut()
    }

    /// A frame was drawn: now and then the pipeline cache is written, when pipelines were built
    /// since it last was.
    pub(crate) fn frame_drawn(&mut self, gpu: &Gpu) {
        self.frames += 1;
        if self.frames % SAVE_EVERY != 60 {
            return;
        }
        let Some(world) = &self.inner else { return };
        let built = world.built_pipelines();
        if built != self.saved && world.save_pipeline_cache(gpu) {
            tracing::debug!("pipeline cache written ({built} pipelines)");
            self.saved = built;
        }
    }
}
