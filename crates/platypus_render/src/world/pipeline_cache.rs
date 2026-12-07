// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Built pipelines kept on disk between runs (`M11-PSO-*`), so a game's second start doesn't
//! compile its shaders again: the driver's pipeline cache (Vulkan, where the device offers
//! `PIPELINE_CACHE`) is read from a file in a folder the host names ([`set_folder`], the player's
//! data folder) when the world renderer is made, every world pipeline is built through it, and
//! its data is written back ([`super::WorldRenderer::save_pipeline_cache`]). The file is per GPU
//! (`wgpu::util::pipeline_cache_key`); one from another driver version is ignored by the driver.

use std::path::PathBuf;
use std::sync::Mutex;

use web_ui_render::Gpu;

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The cache the world renderer opened, with its device: the renderer's other pipelines (bloom,
/// post-processing, fog volumes, culling, skinning, ...) are built through it too
/// (`M11-PSO-02`).
static SHARED: Mutex<Option<(wgpu::Device, wgpu::PipelineCache)>> = Mutex::new(None);

/// Shares `cache` (of `device`) with every pipeline the renderer builds from now on.
pub(super) fn share(device: &wgpu::Device, cache: Option<&wgpu::PipelineCache>) {
    *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = cache.map(|c| (device.clone(), c.clone()));
}

/// Whether pipelines built on `device` now go through a shared cache.
pub fn is_shared(device: &wgpu::Device) -> bool {
    for_device(device).is_some()
}

/// The shared cache when it belongs to `device` (a pipeline must be built with a cache of its
/// own device).
pub(super) fn for_device(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(d, _)| d == device)
        .map(|(_, c)| c.clone())
}

/// The folder pipeline caches are kept in (`None`: none kept).
pub fn set_folder(folder: Option<PathBuf>) {
    *FOLDER.lock().expect("not poisoned") = folder;
}

/// The cache file for this GPU, when caches are kept and the device can have one.
fn file(gpu: &Gpu) -> Option<PathBuf> {
    if !gpu
        .device
        .features()
        .contains(wgpu::Features::PIPELINE_CACHE)
    {
        return None;
    }
    let key = wgpu::util::pipeline_cache_key(&gpu.adapter.get_info())?;
    let folder = FOLDER.lock().expect("not poisoned").clone()?;
    Some(folder.join(format!("{key}.bin")))
}

/// The pipeline cache, with what the file kept (if any).
pub(super) fn open(gpu: &Gpu) -> Option<wgpu::PipelineCache> {
    let path = file(gpu)?;
    let data = std::fs::read(&path).ok();
    // SAFETY: the data is what `get_data` of a cache on this GPU wrote (or nothing); the driver
    // checks it and starts empty when it doesn't fit (`fallback`).
    let cache = unsafe {
        gpu.device
            .create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("world pipelines"),
                data: data.as_deref(),
                fallback: true,
            })
    };
    Some(cache)
}

/// Writes the cache's data to its file (by a temporary file and a rename). Whether it did.
pub(super) fn save(gpu: &Gpu, cache: &wgpu::PipelineCache) -> bool {
    let (Some(path), Some(data)) = (file(gpu), cache.get_data()) else {
        return false;
    };
    let Some(dir) = path.parent() else {
        return false;
    };
    let tmp = path.with_extension("tmp");
    std::fs::create_dir_all(dir).is_ok()
        && std::fs::write(&tmp, data).is_ok()
        && std::fs::rename(&tmp, &path).is_ok()
}
