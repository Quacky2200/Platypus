// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Compute skinning (`M11-SKN-*`): each skinned mesh a frame draws is skinned once, by a compute
//! pass, into one vertex buffer; every pass then draws it as a rigid mesh from its part of that
//! buffer (an identity matrix places it), so a character seen by the camera, the sun's cascades
//! and a spot light's map is skinned once instead of once per pass.
//!
//! As with the bones ([`super::bone_pack`]), a mesh is placed the first time a pass draws it, found
//! by its bones' place in the frame's bone list and its mesh, and the pass skins what was placed
//! since the last pass at the start of its commands ([`ComputeSkin::encode`]): meshes no pass draws
//! (a crowd off screen) are never skinned.
//!
//! Off by default (`PLATYPUS_COMPUTE_SKIN=1` or `WorldRenderer::set_compute_skinning` turn it on):
//! the skinned vertices are written once and read by every pass (48 bytes a vertex), which on an
//! RTX 4050 with 2000 mannequins and four shadow cascades cost more memory traffic than skinning
//! again in each pass's vertex shader saved (`examples/crowd`: 40 ms a frame against 35 to 39). It
//! pays where passes are many (point lights' six faces, mirrors) or the skinning heavy.

use std::cell::RefCell;
use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use web_ui_render::Gpu;

/// Bytes of one skinned vertex (as `super::Vertex`).
const VERTEX_SIZE: u64 = 48;
/// Uniform slots are this far apart (the usual minimum for a dynamic offset).
const STRIDE: u64 = 256;

/// Whether compute skinning starts on (`PLATYPUS_COMPUTE_SKIN=1`).
pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PLATYPUS_COMPUTE_SKIN").is_ok_and(|v| v == "1"))
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuJob {
    first: u32,
    count: u32,
    bone: u32,
    pad: u32,
}

/// One mesh to skin.
struct Job {
    mesh: u32,
    first: u32,
    count: u32,
    bone: u32,
}

/// The frame's placed meshes.
#[derive(Default)]
struct Placed {
    /// By (mesh, first bone in the frame's list): the first vertex in the skinned vertices.
    at: HashMap<(u32, u32), u32>,
    jobs: Vec<Job>,
    /// How many of `jobs` a pass has skinned.
    encoded: usize,
    next: u32,
}

pub(super) struct ComputeSkin {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    jobs_buffer: wgpu::Buffer,
    /// The frame's skinned vertices (a vertex buffer the compute pass writes).
    out: wgpu::Buffer,
    placed: RefCell<Placed>,
    /// The largest buffer the device makes: the skinned vertices never outgrow it.
    max_bytes: u64,
    /// The largest storage binding: a job's window of `out` is this big (or all of `out`).
    max_binding: u64,
    /// Where a job's window of `out` may start (its storage offset alignment).
    align: u64,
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

const OUT_USAGE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE
    .union(wgpu::BufferUsages::VERTEX)
    .union(wgpu::BufferUsages::COPY_SRC);

impl ComputeSkin {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("skin.wgsl"));
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compute skinning"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                entry(1, read, false),
                entry(2, read, false),
                entry(3, read, false),
                // A window of the skinned vertices, placed per job by its dynamic offset.
                entry(
                    4,
                    wgpu::BufferBindingType::Storage { read_only: false },
                    true,
                ),
            ],
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("compute skinning"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("compute skinning"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                }),
            ),
            module: &module,
            entry_point: Some("skin_vertices"),
            compilation_options: Default::default(),
            cache: super::pipeline_cache::for_device(&gpu.device).as_ref(),
        });
        Self {
            pipeline,
            layout,
            jobs_buffer: buffer(gpu, "skinning jobs", STRIDE, wgpu::BufferUsages::UNIFORM),
            out: buffer(gpu, "skinned vertices", VERTEX_SIZE, OUT_USAGE),
            placed: RefCell::new(Placed::default()),
            max_bytes: device.limits().max_buffer_size,
            max_binding: device.limits().max_storage_buffer_binding_size,
            align: u64::from(device.limits().min_storage_buffer_offset_alignment),
        }
    }

    /// Starts a frame.
    pub fn clear(&mut self) {
        *self.placed.get_mut() = Placed::default();
    }

    /// A mesh of `count` vertices skinned by the bones at `bone` in the frame's list: where its
    /// vertices go (placed the first time; the same place after). None when the frame's skinned
    /// vertices would outgrow the largest buffer the device has (it skins in its vertex shader).
    pub fn place(&self, mesh: u32, bone: u32, count: u32) -> Option<u32> {
        let mut p = self.placed.borrow_mut();
        let p = &mut *p;
        if let Some(&first) = p.at.get(&(mesh, bone)) {
            return Some(first);
        }
        if u64::from(p.next + count) * VERTEX_SIZE > self.max_bytes {
            return None;
        }
        let first = p.next;
        p.jobs.push(Job {
            mesh,
            first,
            count,
            bone,
        });
        p.next += count;
        p.at.insert((mesh, bone), first);
        Some(first)
    }

    /// Whether meshes were placed since a pass last skinned.
    pub fn pending(&self) -> bool {
        let p = self.placed.borrow();
        p.encoded < p.jobs.len()
    }

    /// The frame's skinned vertices, from vertex `first` on.
    pub fn vertices(&self, first: u32) -> wgpu::BufferSlice<'_> {
        self.out.slice(u64::from(first) * VERTEX_SIZE..)
    }

    /// Skins the meshes placed since the last call, before the commands that draw them: `source`
    /// gives a mesh's vertex and skin buffers; `bones` must hold every placed bone.
    pub fn encode<'m>(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        bones: &wgpu::Buffer,
        source: impl Fn(u32) -> Option<(&'m wgpu::Buffer, &'m wgpu::Buffer)>,
    ) {
        let placed = self.placed.get_mut();
        let new = &placed.jobs[placed.encoded..];
        if new.is_empty() {
            return;
        }
        let size = u64::from(placed.next) * VERTEX_SIZE;
        if self.out.size() < size {
            // Bigger (no bigger than the device allows, a whole number of alignments): what
            // earlier passes skinned is carried over.
            let size = size
                .next_power_of_two()
                .min(self.max_bytes / self.align * self.align)
                .max(size.div_ceil(self.align) * self.align);
            let grown = buffer(gpu, "skinned vertices", size, OUT_USAGE);
            encoder.copy_buffer_to_buffer(&self.out, 0, &grown, 0, self.out.size());
            self.out = grown;
        }
        let need = new.len() as u64 * STRIDE;
        if self.jobs_buffer.size() < need {
            self.jobs_buffer = buffer(
                gpu,
                "skinning jobs",
                need.next_power_of_two(),
                wgpu::BufferUsages::UNIFORM,
            );
        }
        // Each job writes through a window of the skinned vertices (a binding of the whole buffer
        // can pass the device's binding limit), all windows one size, each placed by a dynamic
        // offset: an aligned one at or before the job's first vertex, kept inside the buffer. The
        // job is told where it starts in its window.
        let span = self.max_binding.min(self.out.size()) / self.align * self.align;
        let last = self.out.size() - span;
        let window = |j: &Job| {
            let start = u64::from(j.first) * VERTEX_SIZE;
            let offset = (start / self.align * self.align).min(last);
            (offset, ((start - offset) / 4) as u32)
        };
        let mut bytes = vec![0u8; need as usize];
        for (k, j) in new.iter().enumerate() {
            let at = k * STRIDE as usize;
            let job = GpuJob {
                first: window(j).1,
                count: j.count,
                bone: j.bone,
                pad: 0,
            };
            bytes[at..at + std::mem::size_of::<GpuJob>()].copy_from_slice(bytemuck::bytes_of(&job));
        }
        gpu.queue.write_buffer(&self.jobs_buffer, 0, &bytes);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("compute skinning"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        // One bind group per mesh: jobs differ only in their dynamic offsets.
        let mut groups: HashMap<u32, Option<wgpu::BindGroup>> = HashMap::new();
        for (k, j) in new.iter().enumerate() {
            let group = groups.entry(j.mesh).or_insert_with(|| {
                let (vertices, skin) = source(j.mesh)?;
                Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("compute skinning"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.jobs_buffer,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<GpuJob>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: vertices.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: skin.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: bones.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.out,
                                offset: 0,
                                size: wgpu::BufferSize::new(span),
                            }),
                        },
                    ],
                }))
            });
            let Some(group) = group else { continue };
            let (offset, _) = window(j);
            pass.set_bind_group(0, &*group, &[(k as u64 * STRIDE) as u32, offset as u32]);
            pass.dispatch_workgroups(j.count.div_ceil(64), 1, 1);
        }
        drop(pass);
        placed.encoded = placed.jobs.len();
    }
}
