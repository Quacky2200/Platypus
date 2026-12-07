// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Culling of the host's shared meshes on the GPU, drawn with indirect draws (`M11-GPU-*`).
//!
//! The renderer's copies ([`super::shared_cache`]) group the opaque shared entries by key into
//! batches. Each frame a compute pass tests every view's shown entries against its frustum and
//! the fog's reach and writes the ones in view into their batch's part of the view's list in
//! `mesh_index`; a second pass writes each batch's `draw_indexed_indirect` arguments. The CPU
//! then issues one indirect draw per batch and view, whatever the number of entries, and does
//! no culling, sorting or index building for them.
//!
//! Shadow maps cull the same way: each layer (a cascade, a cube face) is a job over the main
//! view's shown entries, keeping the casters on the light's layers, with its own list in
//! `shadow_index`.
//!
//! A batch whose mesh has generated LODs has a slot (a part of the list and a draw) per level:
//! the cull pass picks each entry's level as [`super::mesh_lod::LodPick`] does on the CPU.
//! Shadow jobs pick by the camera, so casters draw the level the camera sees.
//!
//! It needs `INDIRECT_FIRST_INSTANCE` (a batch's draw starts at its part of the list); without
//! it the CPU path draws everything, as before.

use super::mesh_lod::{LodPick, LodRange};
use super::shared_cache::{NO_BATCH, SharedCache};
use super::{WorldView, cull};
use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat4, Vec3, Vec4};
use std::ops::Range;
use web_ui_render::Gpu;

/// The uniform block of one job, padded to the offset alignment.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCullView {
    planes: [[f32; 4]; 6],
    eye: [f32; 4],
    forward: [f32; 4],
    cand: [u32; 4],
    batches: [u32; 4],
    extra: [u32; 4],
    /// Occlusion culling (`hiz.rs`): the camera the pyramid was made with, and its viewport
    /// (0 to 1 of the target; a width of 0 leaves the test out).
    occlusion_view_proj: [[f32; 4]; 4],
    occlusion: [f32; 4],
}

/// One culling: a camera's view, or a shadow map layer.
pub(super) struct CullJob<'a> {
    planes: [Vec4; 6],
    eye: Vec3,
    forward: Vec3,
    orthographic: bool,
    /// The fog's reach (negative: none).
    reach: f32,
    /// The places it tests (the view's shown entries: a shadow map's casters are what the
    /// camera shows, as on the CPU).
    candidates: &'a [u32],
    /// The layers kept, a bit each.
    layers: u32,
    /// Only shadow casters, and the near plane left out.
    shadow: bool,
    /// [`LodPick::scale`] (the eye and projection are the camera's).
    lod_scale: f32,
    /// Hi-Z occlusion: the view-projection last frame's pyramid was made with, and the view's
    /// viewport (0 to 1 of the target).
    occlusion: Option<(Mat4, [f32; 4])>,
}

impl<'a> CullJob<'a> {
    /// A camera's view: its shown entries, its frustum, its fog's reach, levels by `pick`.
    pub fn view(view: &'a WorldView, pick: LodPick) -> Self {
        Self {
            planes: cull::Frustum::from_view_proj(view.camera.view_proj).planes(),
            eye: view.camera.position,
            forward: view.camera.forward,
            orthographic: view.camera.orthographic,
            reach: view
                .fog
                .filter(|f| f.cull)
                .and_then(|f| f.cull_distance())
                .unwrap_or(-1.0),
            candidates: &view.shared.shown,
            layers: u32::MAX,
            shadow: false,
            lod_scale: pick.scale,
            occlusion: None,
        }
    }

    /// Also drops what last frame's depth pyramid hides, seen by `view_proj` in `viewport`.
    pub fn with_occlusion(mut self, view_proj: Mat4, viewport: [f32; 4]) -> Self {
        self.occlusion = Some((view_proj, viewport));
        self
    }

    /// A shadow map layer: the casters among `view`'s shown entries on `layers` in the volume
    /// of `matrix` (the near plane left out: what lies between the light and it still casts),
    /// at the levels `pick` (the camera's) gives.
    pub fn shadow(view: &'a WorldView, matrix: Mat4, layers: u32, pick: LodPick) -> Self {
        Self {
            planes: cull::Frustum::from_view_proj(matrix).planes(),
            eye: pick.eye,
            forward: view.camera.forward,
            orthographic: pick.orthographic,
            reach: -1.0,
            candidates: &view.shared.shown,
            layers,
            shadow: true,
            lod_scale: pick.scale,
            occlusion: None,
        }
    }
}

/// One batch's slots: its full mesh's at the batch's own place, its other levels' after every
/// batch's first.
#[derive(Clone, Copy, Debug)]
struct BatchSlots {
    /// Its first level in [`SlotLayout::levels`], and how many it has.
    level: u32,
    levels: u32,
    /// The job-relative slot of its second level.
    more: u32,
    /// Where its further levels' parts of a job's list start.
    extra_base: u32,
}

/// Where each batch's levels sit among a job's slots and in its part of the list.
pub(super) struct SlotLayout {
    levels: Vec<LodRange>,
    batches: Vec<BatchSlots>,
    /// Slots per job.
    slots: u32,
    /// List entries per job: every level of a batch can hold all its entries.
    pub room: u32,
}

impl SlotLayout {
    /// For `cache`'s batches, with each mesh's levels from `levels_of` (none: nothing drawn).
    pub fn new<'m>(cache: &SharedCache, levels_of: impl Fn(u32) -> Option<&'m [LodRange]>) -> Self {
        let n = cache.batches.len() as u32;
        let mut levels = Vec::with_capacity(cache.batches.len());
        let mut batches = Vec::with_capacity(cache.batches.len());
        let (mut more, mut room) = (n, cache.batched());
        for b in &cache.batches {
            let own: &[LodRange] = levels_of(b.key.0).unwrap_or(&[]);
            let first = levels.len() as u32;
            if own.is_empty() {
                levels.push(LodRange::default());
            } else {
                levels.extend_from_slice(own);
            }
            let count = levels.len() as u32 - first;
            batches.push(BatchSlots {
                level: first,
                levels: count,
                more,
                extra_base: room,
            });
            more += count - 1;
            room += b.count * (count - 1);
        }
        Self {
            levels,
            batches,
            slots: more,
            room,
        }
    }

    /// How many levels batch `b` has.
    pub fn levels(&self, b: usize) -> u32 {
        self.batches[b].levels
    }

    /// The job-relative slot of batch `b`'s level `l`.
    pub fn slot(&self, b: usize, l: u32) -> u32 {
        if l == 0 {
            b as u32
        } else {
            self.batches[b].more + l - 1
        }
    }
}

const VIEW_STRIDE: u64 = 256;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPlace {
    lo: [f32; 4],
    hi: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuSlot {
    count: u32,
    base: u32,
    index_count: u32,
    first_index: u32,
    /// A further level's relative error.
    error: f32,
    /// A batch's first slot: its level count, and its second level's slot (job-relative).
    levels: u32,
    more: u32,
    pad: u32,
}

/// Bytes of one batch's indirect arguments.
pub(super) const ARGS_SIZE: u64 = 20;

pub(super) struct GpuCull {
    cull: wgpu::ComputePipeline,
    args: wgpu::ComputePipeline,
    cull_layout: wgpu::BindGroupLayout,
    args_layout: wgpu::BindGroupLayout,
    places: wgpu::Buffer,
    candidates: wgpu::Buffer,
    slots: wgpu::Buffer,
    /// The indirect draw arguments, per view and batch.
    pub indirect: wgpu::Buffer,
    views: wgpu::Buffer,
    /// How many slots' arguments the last encode wrote.
    last_slots: u32,
}

fn entry(binding: u32, ty: wgpu::BufferBindingType, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        },
        count: None,
    }
}

fn buffer(gpu: &Gpu, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// `buffer` at least `size` bytes, made again (empty) when smaller.
fn grow(gpu: &Gpu, b: &mut wgpu::Buffer, label: &str, size: u64, usage: wgpu::BufferUsages) {
    if b.size() < size {
        *b = buffer(gpu, label, size.next_power_of_two(), usage);
    }
}

impl GpuCull {
    /// Whether the device can draw batches from their part of a list.
    pub fn supported(gpu: &Gpu) -> bool {
        gpu.device
            .features()
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
    }

    /// The instances the last encode's draws hold (the entries its jobs kept), read back from
    /// the GPU: for tests.
    pub fn drawn(&self, gpu: &Gpu) -> u64 {
        let size = u64::from(self.last_slots) * ARGS_SIZE;
        if size == 0 {
            return 0;
        }
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu cull read-back"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.indirect, 0, &read, 0, size);
        gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        if gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .is_err()
            || !matches!(rx.recv(), Ok(Ok(())))
        {
            return 0;
        }
        let Ok(data) = read.get_mapped_range(..) else {
            return 0;
        };
        let words: &[u32] = bytemuck::cast_slice(&data);
        // Each slot's arguments: index count, instance count, first index, base vertex, first
        // instance.
        words.chunks(5).map(|a| u64::from(a[1])).sum()
    }

    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("gpu_cull.wgsl"));
        let uniform = wgpu::BufferBindingType::Uniform;
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu cull"),
            entries: &[
                entry(0, uniform, true),
                entry(1, read, false),
                entry(2, read, false),
                entry(3, write, false),
                entry(4, write, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let args_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu cull args"),
            entries: &[
                entry(0, uniform, true),
                entry(3, write, false),
                entry(5, write, false),
            ],
        });
        let pipeline = |layout: &wgpu::BindGroupLayout, entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("gpu cull"),
                        bind_group_layouts: &[Some(layout)],
                        immediate_size: 0,
                    }),
                ),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: super::pipeline_cache::for_device(&gpu.device).as_ref(),
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        Self {
            cull: pipeline(&cull_layout, "cull"),
            args: pipeline(&args_layout, "args"),
            cull_layout,
            args_layout,
            places: buffer(gpu, "gpu cull places", 0, storage),
            candidates: buffer(gpu, "gpu cull candidates", 0, storage),
            slots: buffer(gpu, "gpu cull slots", 0, storage),
            indirect: buffer(
                gpu,
                "gpu cull indirect",
                0,
                storage | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_SRC,
            ),
            views: buffer(
                gpu,
                "gpu cull views",
                VIEW_STRIDE,
                wgpu::BufferUsages::UNIFORM,
            ),
            last_slots: 0,
        }
    }

    /// Brings the GPU's entry boxes and batches up to date: all of them after the batches were
    /// made again (or the buffer grew), else the runs of places that changed.
    pub fn update_places(&mut self, gpu: &Gpu, cache: &mut SharedCache, changed: &[Range<usize>]) {
        let n = cache.boxes.len();
        let size = (n * std::mem::size_of::<GpuPlace>()) as u64;
        let mut all = std::mem::take(&mut cache.batches_changed);
        if self.places.size() < size {
            grow(
                gpu,
                &mut self.places,
                "gpu cull places",
                size,
                wgpu::BufferUsages::STORAGE,
            );
            all = true;
        }
        let place = |i: usize| {
            let batch = cache.batch_of.get(i).copied().unwrap_or(NO_BATCH);
            let (lo, hi) = cache.boxes[i].unwrap_or_default();
            GpuPlace {
                lo: [lo.x, lo.y, lo.z, f32::from_bits(batch)],
                hi: [
                    hi.x,
                    hi.y,
                    hi.z,
                    f32::from_bits(cache.flags.get(i).copied().unwrap_or(0)),
                ],
            }
        };
        let write = |range: Range<usize>| {
            let data: Vec<GpuPlace> = range.clone().map(place).collect();
            gpu.queue.write_buffer(
                &self.places,
                (range.start * std::mem::size_of::<GpuPlace>()) as u64,
                bytemuck::cast_slice(&data),
            );
        };
        if all {
            if n > 0 {
                write(0..n);
            }
        } else {
            for r in changed {
                write(r.clone());
            }
        }
    }

    /// Encodes the jobs: job `k`'s list starts at `out_base + k * layout.room` in `out`, which
    /// must hold that many. Gives each job's first slot (its batches' indirect arguments are at
    /// that plus [`SlotLayout::slot`]), or nothing when there are no batches.
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        frame: CullFrame<'_>,
    ) -> Option<Vec<u32>> {
        let CullFrame {
            jobs,
            cache,
            layout,
            out,
            out_base,
            hiz,
        } = frame;
        let batches = cache.batches.len() as u32;
        // The slots of one job: each batch's full mesh, then its further levels.
        let mut job_slots: Vec<GpuSlot> = Vec::with_capacity(layout.slots as usize);
        for (b, s) in cache.batches.iter().zip(&layout.batches) {
            let full = layout.levels[s.level as usize];
            job_slots.push(GpuSlot {
                count: 0,
                base: b.base,
                index_count: full.count,
                first_index: full.first,
                error: 0.0,
                levels: s.levels,
                more: s.more,
                pad: 0,
            });
        }
        for (b, s) in cache.batches.iter().zip(&layout.batches) {
            for l in 1..s.levels {
                let level = layout.levels[(s.level + l) as usize];
                job_slots.push(GpuSlot {
                    count: 0,
                    base: s.extra_base + (l - 1) * b.count,
                    index_count: level.count,
                    first_index: level.first,
                    error: level.error,
                    levels: 0,
                    more: 0,
                    pad: 0,
                });
            }
        }
        let mut candidates: Vec<u32> = Vec::new();
        let mut uniforms: Vec<GpuCullView> = Vec::new();
        let mut slots: Vec<GpuSlot> = Vec::new();
        let mut first_slots = Vec::with_capacity(jobs.len());
        for (k, job) in jobs.iter().enumerate() {
            let first_slot = slots.len() as u32;
            first_slots.push(first_slot);
            let first = candidates.len() as u32;
            candidates.extend_from_slice(job.candidates);
            let count = job.candidates.len() as u32;
            uniforms.push(GpuCullView {
                planes: job.planes.map(|p| p.to_array()),
                eye: job.eye.extend(job.reach).to_array(),
                forward: job
                    .forward
                    .extend(f32::from(u8::from(job.orthographic)))
                    .to_array(),
                cand: [first, count, out_base + k as u32 * layout.room, first_slot],
                batches: [layout.slots, 0, 0, 0],
                extra: [
                    job.lod_scale.to_bits(),
                    job.layers,
                    u32::from(job.shadow),
                    u32::from(job.shadow),
                ],
                occlusion_view_proj: job
                    .occlusion
                    .map_or(Mat4::IDENTITY, |o| o.0)
                    .to_cols_array_2d(),
                occlusion: job.occlusion.map_or([0.0; 4], |o| o.1),
            });
            slots.extend_from_slice(&job_slots);
        }
        if uniforms.is_empty() || batches == 0 {
            return None;
        }
        let storage = wgpu::BufferUsages::STORAGE;
        let bytes = |n: usize, each: usize| (n * each) as u64;
        grow(
            gpu,
            &mut self.candidates,
            "gpu cull candidates",
            bytes(candidates.len().max(1), 4),
            storage,
        );
        grow(
            gpu,
            &mut self.slots,
            "gpu cull slots",
            bytes(slots.len(), std::mem::size_of::<GpuSlot>()),
            storage,
        );
        grow(
            gpu,
            &mut self.indirect,
            "gpu cull indirect",
            bytes(slots.len(), ARGS_SIZE as usize),
            storage | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_SRC,
        );
        grow(
            gpu,
            &mut self.views,
            "gpu cull views",
            uniforms.len() as u64 * VIEW_STRIDE,
            wgpu::BufferUsages::UNIFORM,
        );
        if !candidates.is_empty() {
            gpu.queue
                .write_buffer(&self.candidates, 0, bytemuck::cast_slice(&candidates));
        }
        gpu.queue
            .write_buffer(&self.slots, 0, bytemuck::cast_slice(&slots));
        gpu.queue
            .write_buffer(&self.views, 0, bytemuck::cast_slice(&uniforms));
        let view_binding = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.views,
            offset: 0,
            size: wgpu::BufferSize::new(std::mem::size_of::<GpuCullView>() as u64),
        });
        let cull_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu cull"),
            layout: &self.cull_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.places.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.candidates.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.slots.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: out.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(hiz),
                },
            ],
        });
        let args_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu cull args"),
            layout: &self.args_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view_binding,
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.slots.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.indirect.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("gpu cull"),
            timestamp_writes: None,
        });
        for (k, u) in uniforms.iter().enumerate() {
            let offset = (k as u64 * VIEW_STRIDE) as u32;
            pass.set_pipeline(&self.cull);
            pass.set_bind_group(0, &cull_group, &[offset]);
            pass.dispatch_workgroups(u.cand[1].div_ceil(64), 1, 1);
        }
        drop(pass);
        // Counting is done for every view before any arguments are read.
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("gpu cull args"),
            timestamp_writes: None,
        });
        for k in 0..uniforms.len() {
            let offset = (k as u64 * VIEW_STRIDE) as u32;
            pass.set_pipeline(&self.args);
            pass.set_bind_group(0, &args_group, &[offset]);
            pass.dispatch_workgroups(layout.slots.div_ceil(64), 1, 1);
        }
        self.last_slots = slots.len() as u32;
        Some(first_slots)
    }
}

/// What one encoding of culling jobs works from.
pub(super) struct CullFrame<'a> {
    pub jobs: &'a [CullJob<'a>],
    pub cache: &'a SharedCache,
    /// Where each batch's levels go.
    pub layout: &'a SlotLayout,
    /// The index list the jobs' lists go into (`mesh_index`, or `shadow_index`).
    pub out: &'a wgpu::Buffer,
    /// Where the first job's list starts in `out` (after the CPU's lists).
    pub out_base: u32,
    /// Last frame's depth pyramid (`hiz.rs`), for jobs with occlusion culling.
    pub hiz: &'a wgpu::TextureView,
}
