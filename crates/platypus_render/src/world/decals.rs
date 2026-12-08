// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Decals (`M11-DCL-*`): images projected onto the meshes inside a box (bullet holes, blood,
//! graffiti, puddles, road markings). They are forward decals: the mesh shader (`with_decals` in
//! `world.wgsl`) loops over the view's decals, and where a pixel falls inside one's box it mixes
//! the decal into the surface before lighting (its colour, and its normal map and smoothness when
//! it has them), so a decal is lit and shadowed like the surface it lies on. No extra pass, and
//! MSAA needs nothing special.
//!
//! The decals' images share two atlases, one of colour (sRGB) and one of normal maps (linear):
//! each image is drawn into a 256 x 256 slot (from the mip nearest that size) the first time a
//! decal uses it, then its slot's mips down to 16 x 16 (so a far decal doesn't sparkle), and a
//! slot no decal uses is given to the next new image when an atlas is full.
//!
//! Each view has its own list (cameras see the decals on their layers), up to [`MAX_DECALS`] of
//! the highest `priority` in it, drawn in priority order (higher on top). A view whose lights are
//! tiled, or that has many decals, also gets per-tile masks of the decals reaching each screen
//! tile (`tiles.rs`), so a pixel tests only those.

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat4, Vec3};

use crate::Gpu;

/// The most decals a view draws (the uniform buffer's size; those of lowest priority are left
/// out).
pub const MAX_DECALS: usize = 64;
const SLOT: u32 = 256;
const ATLAS: u32 = 2048;
const PER_ROW: u32 = ATLAS / SLOT;
const SLOTS: usize = (PER_ROW * PER_ROW) as usize;
/// Mips per atlas: a slot goes down to 16 x 16 (smaller would bleed into its neighbours).
pub(crate) const MIPS: u32 = 5;
/// The atlases' texture: two layers, colour (layer 0, its bytes sRGB) and normal maps (layer 1,
/// linear), in one binding (`M11-AO-02` needed the other). The colour layer is drawn through sRGB
/// views (mips averaged in linear light); the mesh shader decodes it.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const NORMALS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// One decal: a box in the world and what it puts on the surfaces inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Decal {
    /// The box: a unit cube (-0.5 to 0.5 on each axis) through this matrix (the object's, with the
    /// decal's size in it). It projects along its -z (the engine's forward); the image's x and y
    /// follow the box's.
    pub model: Mat4,
    /// Multiplies the image (linear, alpha the opacity).
    pub color: [f32; 4],
    /// The image (a texture id of [`crate::WorldRenderer::set_texture`]); none paints the colour.
    pub texture: Option<u32>,
    /// How far a surface may turn from facing the decal (degrees) before it fades out.
    pub angle_fade: f32,
    /// A tangent-space normal map pressed into the surface (dents, cracks, embossed lettering).
    pub normal_texture: Option<u32>,
    /// How strongly the normal map bends the surface (1: as drawn).
    pub normal_strength: f32,
    /// The smoothness it gives the surface where it lies (a wet puddle), or none to leave it.
    pub smoothness: Option<f32>,
    /// Whether it paints its colour (false: only its normal map and smoothness, by its alpha).
    pub paint_color: bool,
    /// Higher priorities draw on top, and are kept when a view has more than [`MAX_DECALS`].
    pub priority: i32,
}

impl Default for Decal {
    fn default() -> Self {
        Decal {
            model: Mat4::IDENTITY,
            color: [1.0; 4],
            texture: None,
            angle_fade: 70.0,
            normal_texture: None,
            normal_strength: 1.0,
            smoothness: None,
            paint_color: true,
            priority: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuDecal {
    to_box: [[f32; 4]; 4],
    color: [f32; 4],
    /// The image's place in the colour atlas (uv: x, y, width, height); width 0: no image.
    rect: [f32; 4],
    /// xyz: the way it projects (world, unit); w: the cosine where the angle fade ends.
    dir: [f32; 4],
    /// The normal map's place in the normals atlas (width 0: none).
    normal_rect: [f32; 4],
    /// xyz: the box's x axis (world, unit: the image's x); w: the smoothness it gives (< 0: none).
    axis: [f32; 4],
    /// x: normal strength; y: the world size of an atlas texel at mip 0 (for the mip); z: 1 when
    /// it paints its colour.
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuDecals {
    count: [u32; 4],
    items: [GpuDecal; MAX_DECALS],
}

const BLIT: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> Out {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: Out;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // The mip nearest the slot's size, so a big image doesn't sparkle when shrunk.
    let dims = vec2<f32>(textureDimensions(src, 0));
    let lod = max(log2(max(dims.x, dims.y) / 256.0), 0.0);
    return textureSampleLevel(src, samp, in.uv, lod);
}

// A slot's next mip: the average of the four texels under each pixel of the level above (the
// viewport is the slot at this level, so the pixel's position finds them).
@fragment
fn down(in: Out) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.pos.xy) * 2;
    let a = textureLoad(src, p, 0) + textureLoad(src, p + vec2<i32>(1, 0), 0);
    let b = textureLoad(src, p + vec2<i32>(0, 1), 0) + textureLoad(src, p + vec2<i32>(1, 1), 0);
    return (a + b) * 0.25;
}
"#;

/// One atlas: a layer of the shared texture, a view of it per mip (in `format`) and which texture
/// is in each slot (the views keep the texture).
struct Atlas {
    levels: Vec<wgpu::TextureView>,
    slots: [Option<u32>; SLOTS],
    blit: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
}

impl Atlas {
    fn new(
        gpu: &Gpu,
        texture: &wgpu::Texture,
        layer: u32,
        format: wgpu::TextureFormat,
        module: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
    ) -> Atlas {
        let device = &gpu.device;
        let label = "decal atlas";
        let levels = (0..MIPS)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(format),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: super::pipeline_cache::for_device(&gpu.device).as_ref(),
            })
        };
        Atlas {
            levels,
            slots: [None; SLOTS],
            blit: pipeline("fs"),
            down: pipeline("down"),
        }
    }
}

/// The atlases of decal images and the views' decals as the mesh shader reads them.
pub(crate) struct DecalAtlas {
    /// Both atlases (every mip; layer 0 colour, which light cookies share, layer 1 normal maps).
    pub view: wgpu::TextureView,
    /// The first view's decals, for passes that don't draw them (their layouts bind a list).
    pub buffer: wgpu::Buffer,
    color: Atlas,
    normals: Atlas,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Each view's decals, in priority order, ready for its uniform, and their bounds.
    views: Vec<ViewDecals>,
    /// How many decals the first view has (0 skips the loop in the shader).
    pub count: usize,
}

/// A view's decals: the uniform's bytes and each decal's bounding sphere (for tiles).
#[derive(Default)]
pub(crate) struct ViewDecals {
    items: Vec<GpuDecal>,
    pub spheres: Vec<(Vec3, f32)>,
}

impl ViewDecals {
    /// The uniform the mesh shader reads.
    fn uniform(&self) -> GpuDecals {
        let mut out = GpuDecals::zeroed();
        out.count = [self.items.len() as u32, 0, 0, 0];
        out.items[..self.items.len()].copy_from_slice(&self.items);
        out
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

/// The decals a view keeps: at most [`MAX_DECALS`] of the highest priority, in priority order
/// (lowest first, so higher ones paint over them), equal priorities in the order given.
pub(crate) fn kept(decals: &[Decal]) -> Vec<&Decal> {
    let mut by_priority: Vec<(usize, &Decal)> = decals.iter().enumerate().collect();
    // Highest first to choose, then back to drawing order.
    by_priority.sort_by(|a, b| b.1.priority.cmp(&a.1.priority).then(a.0.cmp(&b.0)));
    by_priority.truncate(MAX_DECALS);
    by_priority.sort_by(|a, b| a.1.priority.cmp(&b.1.priority).then(a.0.cmp(&b.0)));
    by_priority.into_iter().map(|(_, d)| d).collect()
}

impl DecalAtlas {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decals"),
            size: std::mem::size_of::<GpuDecals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("decal blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("decal blit"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("decal atlas"),
            size: wgpu::Extent3d {
                width: ATLAS,
                height: ATLAS,
                depth_or_array_layers: 2,
            },
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[COLOR],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let color = Atlas::new(gpu, &texture, 0, COLOR, &module, &pipeline_layout);
        let normals = Atlas::new(gpu, &texture, 1, NORMALS, &module, &pipeline_layout);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("decal blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            view,
            buffer,
            color,
            normals,
            layout,
            sampler,
            views: Vec::new(),
            count: 0,
        }
    }

    /// The slot of `atlas` holding texture `id`, drawing it (and its mips) in first when it isn't
    /// there (a slot no decal of `in_use` needs makes room); none when its image isn't loaded or
    /// the atlas is full of images in use.
    fn slot_for(
        gpu: &Gpu,
        atlas: &mut Atlas,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        id: u32,
        in_use: &[u32],
        source: &dyn Fn(u32) -> Option<wgpu::TextureView>,
    ) -> Option<usize> {
        if let Some(i) = atlas.slots.iter().position(|s| *s == Some(id)) {
            return Some(i);
        }
        let src = source(id)?;
        let free = atlas.slots.iter().position(Option::is_none).or_else(|| {
            atlas
                .slots
                .iter()
                .position(|s| s.is_some_and(|t| !in_use.contains(&t)))
        })?;
        let group = |view: &wgpu::TextureView| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("decal blit"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let (x, y) = slot_origin(free);
        // The image into mip 0, then each mip from the one above.
        for level in 0..MIPS {
            let (from, pipeline) = if level == 0 {
                (group(&src), &atlas.blit)
            } else {
                (group(&atlas.levels[level as usize - 1]), &atlas.down)
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("decal blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &atlas.levels[level as usize],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let (lx, ly, size) = (x >> level, y >> level, SLOT >> level);
            pass.set_viewport(lx as f32, ly as f32, size as f32, size as f32, 0.0, 1.0);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &from, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        atlas.slots[free] = Some(id);
        Some(free)
    }

    /// Makes each view's decals (`views`: each view's list), drawing new images into the atlases
    /// first, the lights' cookies (`cookies`, texture ids) too. `color` gives a texture id's sRGB
    /// view and `linear` its linear one (none while it is loading: that decal or cookie waits).
    pub fn update(
        &mut self,
        gpu: &Gpu,
        views: &[&[Decal]],
        cookies: &[u32],
        color: &dyn Fn(u32) -> Option<wgpu::TextureView>,
        linear: &dyn Fn(u32) -> Option<wgpu::TextureView>,
    ) {
        let in_use: Vec<u32> = views
            .iter()
            .flat_map(|v| v.iter().filter_map(|d| d.texture))
            .chain(cookies.iter().copied())
            .collect();
        let normals_in_use: Vec<u32> = views
            .iter()
            .flat_map(|v| v.iter().filter_map(|d| d.normal_texture))
            .collect();
        for &id in cookies {
            Self::slot_for(
                gpu,
                &mut self.color,
                &self.layout,
                &self.sampler,
                id,
                &in_use,
                color,
            );
        }
        self.views.clear();
        for decals in views {
            let mut out = ViewDecals::default();
            for d in kept(decals) {
                let rect = match d.texture {
                    None => [0.0; 4],
                    Some(id) => match Self::slot_for(
                        gpu,
                        &mut self.color,
                        &self.layout,
                        &self.sampler,
                        id,
                        &in_use,
                        color,
                    ) {
                        Some(slot) => slot_rect(slot),
                        // Its image isn't there yet: shown once it is.
                        None => continue,
                    },
                };
                let normal_rect = match d.normal_texture {
                    None => [0.0; 4],
                    Some(id) => match Self::slot_for(
                        gpu,
                        &mut self.normals,
                        &self.layout,
                        &self.sampler,
                        id,
                        &normals_in_use,
                        linear,
                    ) {
                        Some(slot) => slot_rect(slot),
                        None => continue,
                    },
                };
                let dir = d.model.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
                let x = d.model.transform_vector3(Vec3::X);
                let width = x.length().max(d.model.transform_vector3(Vec3::Y).length());
                let x = x.normalize_or(Vec3::X);
                let center = d.model.transform_point3(Vec3::ZERO);
                let radius = (d.model.transform_vector3(Vec3::X).length_squared()
                    + d.model.transform_vector3(Vec3::Y).length_squared()
                    + d.model.transform_vector3(Vec3::Z).length_squared())
                .sqrt()
                    * 0.5;
                out.items.push(GpuDecal {
                    to_box: d.model.inverse().to_cols_array_2d(),
                    color: d.color,
                    rect,
                    dir: [
                        dir.x,
                        dir.y,
                        dir.z,
                        d.angle_fade.clamp(0.0, 180.0).to_radians().cos(),
                    ],
                    normal_rect,
                    axis: [
                        x.x,
                        x.y,
                        x.z,
                        d.smoothness.map_or(-1.0, |s| s.clamp(0.0, 1.0)),
                    ],
                    params: [
                        d.normal_strength,
                        width / SLOT as f32,
                        f32::from(u8::from(d.paint_color)),
                        0.0,
                    ],
                });
                out.spheres.push((center, radius));
            }
            self.views.push(out);
        }
        let first = self
            .views
            .first()
            .map(ViewDecals::uniform)
            .unwrap_or_else(GpuDecals::zeroed);
        self.count = first.count[0] as usize;
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(&first));
    }

    /// View `i`'s decals (none when it has none, or past the views made).
    pub fn view(&self, i: usize) -> Option<&ViewDecals> {
        self.views.get(i)
    }

    /// A uniform buffer of view `i`'s decals, for its bind group.
    pub fn view_buffer(&self, gpu: &Gpu, i: usize) -> wgpu::Buffer {
        let decals = self
            .views
            .get(i)
            .map(ViewDecals::uniform)
            .unwrap_or_else(GpuDecals::zeroed);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view decals"),
            size: std::mem::size_of::<GpuDecals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&buffer, 0, bytemuck::bytes_of(&decals));
        buffer
    }

    /// Where texture `id` is in the colour atlas (uv rectangle), if it has been drawn in.
    pub fn rect_of(&self, id: u32) -> Option<[f32; 4]> {
        self.color
            .slots
            .iter()
            .position(|s| *s == Some(id))
            .map(slot_rect)
    }

    /// Whether the normals atlas holds texture `id` (tests).
    #[cfg(test)]
    fn has_normal(&self, id: u32) -> bool {
        self.normals.slots.contains(&Some(id))
    }
}

fn slot_origin(slot: usize) -> (u32, u32) {
    let slot = slot as u32;
    ((slot % PER_ROW) * SLOT, (slot / PER_ROW) * SLOT)
}

/// A slot's rectangle in atlas uv, half a texel in from its edges (no bleeding from the next).
fn slot_rect(slot: usize) -> [f32; 4] {
    let (x, y) = slot_origin(slot);
    let texel = 1.0 / ATLAS as f32;
    let size = SLOT as f32 / ATLAS as f32;
    [
        x as f32 * texel + texel * 0.5,
        y as f32 * texel + texel * 0.5,
        size - texel,
        size - texel,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-DCL-01
    #[test]
    fn slots_tile_the_atlas_without_overlapping() {
        assert_eq!(slot_origin(0), (0, 0));
        assert_eq!(slot_origin(1), (SLOT, 0));
        assert_eq!(slot_origin(PER_ROW as usize), (0, SLOT));
        assert_eq!(slot_origin(SLOTS - 1), (ATLAS - SLOT, ATLAS - SLOT));
        let a = slot_rect(0);
        let b = slot_rect(1);
        assert!(a[0] + a[2] < b[0], "a gap of a texel between neighbours");
        assert_eq!(std::mem::size_of::<GpuDecals>(), 16 + MAX_DECALS * 160);
        // The smallest mip still has a slot of whole texels.
        assert_eq!(SLOT >> (MIPS - 1), 16);
    }

    // M11-DCL-05
    #[test]
    fn a_view_keeps_its_highest_priority_decals_and_draws_them_lowest_first() {
        let d = |priority: i32, x: f32| Decal {
            model: Mat4::from_translation(Vec3::X * x),
            priority,
            ..Default::default()
        };
        let list = vec![d(5, 0.0), d(-1, 1.0), d(5, 2.0), d(0, 3.0)];
        let order: Vec<f32> = kept(&list).iter().map(|d| d.model.w_axis.x).collect();
        assert_eq!(
            order,
            [1.0, 3.0, 0.0, 2.0],
            "priority, then the order given"
        );
        // More than fit: the lowest priorities go.
        let many: Vec<Decal> = (0..MAX_DECALS as i32 + 10)
            .map(|i| d(i, i as f32))
            .collect();
        let k = kept(&many);
        assert_eq!(k.len(), MAX_DECALS);
        assert_eq!(k[0].priority, 10, "the ten lowest left out");
    }

    // M11-DCL-04
    #[test]
    fn normal_maps_go_to_their_own_atlas_with_mips() {
        let gpu = crate::testing::shared_gpu();
        let mut atlas = DecalAtlas::new(&gpu);
        let image = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = image.create_view(&Default::default());
        let decal = Decal {
            normal_texture: Some(7),
            smoothness: Some(0.9),
            paint_color: false,
            ..Default::default()
        };
        let list = [decal];
        let views: [&[Decal]; 2] = [&list, &[]];
        atlas.update(&gpu, &views, &[], &|_| None, &|_| Some(view.clone()));
        assert!(atlas.has_normal(7));
        assert_eq!(atlas.rect_of(7), None, "not in the colour atlas");
        assert_eq!(atlas.view(0).map(ViewDecals::len), Some(1));
        assert_eq!(
            atlas.view(1).map(ViewDecals::len),
            Some(0),
            "each view its own list"
        );
        assert_eq!(atlas.count, 1);
    }
}
