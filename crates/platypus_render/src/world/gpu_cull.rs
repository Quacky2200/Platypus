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
//! It needs `INDIRECT_FIRST_INSTANCE` (a batch's draw starts at its part of the list); without
//! it the CPU path draws everything, as before.

use super::shared_cache::{NO_BATCH, SharedCache};
use super::{WorldView, cull};
use bytemuck::{Pod, Zeroable};
use std::ops::Range;
use web_ui_render::Gpu;

/// The uniform block of one view's culling, padded to the offset alignment.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCullView {
    planes: [[f32; 4]; 6],
    eye: [f32; 4],
    forward: [f32; 4],
    cand: [u32; 4],
    batches: [u32; 4],
    pad: [[f32; 4]; 6],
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
                cache: None,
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
                storage | wgpu::BufferUsages::INDIRECT,
            ),
            views: buffer(
                gpu,
                "gpu cull views",
                VIEW_STRIDE,
                wgpu::BufferUsages::UNIFORM,
            ),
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
                hi: [hi.x, hi.y, hi.z, 0.0],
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

    /// Encodes the culling of each culled view's shown shared entries (`culled[v]`): its list
    /// starts at `out_base + v * batched` in `mesh_index`. Gives each culled view's first batch
    /// slot (its batches' indirect arguments follow from there).
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        frame: CullFrame<'_>,
    ) -> Vec<Option<u32>> {
        let CullFrame {
            views,
            culled,
            cache,
            index_counts,
            mesh_index,
            out_base,
        } = frame;
        let batches = cache.batches.len() as u32;
        let batched = cache.batched();
        let mut candidates: Vec<u32> = Vec::new();
        let mut uniforms: Vec<GpuCullView> = Vec::new();
        let mut slots: Vec<GpuSlot> = Vec::new();
        let mut first_slots = vec![None; views.len()];
        for (v, view) in views.iter().enumerate() {
            if !culled[v] {
                continue;
            }
            let frustum = cull::Frustum::from_view_proj(view.camera.view_proj);
            let reach = view
                .fog
                .filter(|f| f.cull)
                .and_then(|f| f.cull_distance())
                .unwrap_or(-1.0);
            let first_slot = slots.len() as u32;
            first_slots[v] = Some(first_slot);
            let first = candidates.len() as u32;
            candidates.extend_from_slice(&view.shared.shown);
            let k = uniforms.len() as u32;
            uniforms.push(GpuCullView {
                planes: frustum.planes().map(|p| p.to_array()),
                eye: view.camera.position.extend(reach).to_array(),
                forward: view
                    .camera
                    .forward
                    .extend(f32::from(u8::from(view.camera.orthographic)))
                    .to_array(),
                cand: [
                    first,
                    view.shared.shown.len() as u32,
                    out_base + k * batched,
                    first_slot,
                ],
                batches: [batches, 0, 0, 0],
                pad: Zeroable::zeroed(),
            });
            slots.extend(
                cache
                    .batches
                    .iter()
                    .zip(index_counts)
                    .map(|(b, &count)| GpuSlot {
                        count: 0,
                        base: b.base,
                        index_count: count,
                        pad: 0,
                    }),
            );
        }
        if uniforms.is_empty() || batches == 0 {
            return vec![None; views.len()];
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
            bytes(slots.len(), 16),
            storage,
        );
        grow(
            gpu,
            &mut self.indirect,
            "gpu cull indirect",
            bytes(slots.len(), ARGS_SIZE as usize),
            storage | wgpu::BufferUsages::INDIRECT,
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
                    resource: mesh_index.as_entire_binding(),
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
            pass.dispatch_workgroups(batches.div_ceil(64), 1, 1);
        }
        first_slots
    }
}

/// What one frame's culling works from.
pub(super) struct CullFrame<'a> {
    pub views: &'a [WorldView],
    /// Per view: whether its shared meshes are culled here.
    pub culled: &'a [bool],
    pub cache: &'a SharedCache,
    /// Per batch: its mesh's index count.
    pub index_counts: &'a [u32],
    pub mesh_index: &'a wgpu::Buffer,
    /// Where the first culled view's list starts in `mesh_index` (after the CPU's lists).
    pub out_base: u32,
}
