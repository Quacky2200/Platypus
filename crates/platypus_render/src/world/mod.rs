// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The 3D world pass (M5): what the cameras see, drawn before the screen UI.
//!
//! The world is lit meshes ([`MeshInstance`], built-in primitives or meshes set with
//! [`WorldRenderer::set_mesh`]) and quads: coloured or textured planes, such as UI
//! panels in the world. Each camera is a [`WorldView`] with its own viewport and lights;
//! views are drawn in order, each first filling its viewport with its background (which
//! also resets depth there), so later cameras draw over earlier ones, like Unity's camera
//! depth. Opaque meshes go first, then see-through meshes and quads back to front, so
//! they blend over what's behind them. Textures are either the frame's (UI panels,
//! passed to each render) or kept by the renderer ([`WorldRenderer::set_texture`]).

mod ambient;
pub mod baked;
pub mod bloom;
mod bone_pack;
pub mod cull;
mod decals;
pub mod environment;
mod fill;
pub mod frame_times;
mod fxaa;
mod gpu_cull;
mod hiz;
pub mod mesh;
pub mod mesh_lod;
pub mod pipeline;
pub mod pipeline_cache;
mod post;
mod scene_grab;
pub mod shader;
pub mod shader_graph;
mod shadows;
mod shared_cache;
mod skinning;
pub mod streaming;
pub mod texture;
mod tiles;
mod upscale;
pub mod vertex_animation;
mod volume;

use bytemuck::{Pod, Zeroable};
use platypus_core::glam::{Mat3, Mat4, Vec3, Vec4Swizzles};
use std::collections::HashMap;
use std::ops::Range;

pub use post::{POST_PARAMS, PostEffect, PostParamType, PostShader};

use crate::{Color, Gpu, RenderTarget};
pub use bloom::{
    AutoExposure, Bloom, ExposureReading, Grading, MAX_CURVE_POINTS, Metering, Tonemapping,
};
pub use decals::{Decal, MAX_DECALS};
pub use environment::Sky;
pub use fill::{FillRule, tessellate_fill};
pub use mesh::{MeshData, MeshLod, primitive};
pub use pipeline::PipelineAsset;
use texture::SamplerKey;
pub use texture::{
    Anisotropic, CookedTexture, TexelFormat, TextureData, TextureFilter, TextureWrap, mip_chain,
};
pub use vertex_animation::{VertexAnimationData, VertexAnimationPlay};

/// A box in the world: its least and greatest corners.
type WorldBox = (Vec3, Vec3);

/// A texture a quad or mesh is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorldTexture {
    /// Index into the `textures` given to [`WorldRenderer::render_views`].
    Frame(usize),
    /// One set with [`WorldRenderer::set_texture`] (the missing checker until it exists).
    Asset(u32),
    /// A mirror's reflection, rendered by the renderer this frame (set internally).
    Reflection(usize),
}

/// A reflection probe (Unity's): a cubemap of the scene seen from `position`, which
/// meshes inside its box reflect instead of the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReflectionProbe {
    /// Identifies it across frames (its cubemap is kept between renders).
    pub id: u32,
    pub position: Vec3,
    /// Half the size of its box of influence, which is centred on `position`.
    pub half_extents: Vec3,
    /// The cubemap's face size in texels (a power of two).
    pub resolution: u32,
    /// Reflections are corrected for the box's walls (rooms), not taken as infinitely far.
    pub box_projection: bool,
    /// Render it this frame (it's also rendered when first seen or resized).
    pub render: bool,
    /// The layers it captures, a bit each (Unity's `cullingMask`).
    pub culling_mask: u32,
}

/// A flat mirror: the plane a mesh reflects the scene in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mirror {
    /// The plane's normal, pointing out of the reflecting side (world space).
    pub normal: Vec3,
    /// A point on the plane.
    pub point: Vec3,
    /// The layers it reflects, a bit each.
    pub culling_mask: u32,
}

/// A culling mask with every layer.
pub const ALL_LAYERS: u32 = u32::MAX;

/// Whether `mask` has `layer`'s bit.
pub fn in_mask(mask: u32, layer: u8) -> bool {
    mask & (1u32 << (layer & 31)) != 0
}

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// How much a view-projection element may change between frames for occlusion culling to use
/// last frame's pyramid (a camera nearly still: a moved one would test against an old view).
const OCCLUSION_STILL: f32 = 0.02;

/// Render textures hold finished (graded) colours, like the screen.
pub const RENDER_TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The open cone light beams are drawn with ([`mesh::beam`]).
pub const BEAM_MESH: u32 = PRIMITIVE_BASE + 0xFFFE;

/// How a surface covers what's behind it (Unity's Standard shader rendering modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RenderMode {
    /// Solid. A colour alpha below 1 still draws it as [`RenderMode::Fade`] (scripts'
    /// see-through colours keep working without picking a mode).
    #[default]
    Opaque,
    /// Solid, with holes where the alpha (texture × colour) is below the cut-off: leaves,
    /// fences. Casts shadows with the same holes.
    Cutout,
    /// Everything fades with the alpha, highlights and reflections too: fading objects out.
    Fade,
    /// See-through, but highlights and reflections stay: glass, clear plastic.
    Transparent,
}

/// A material's textures besides the main one (Unity's Standard shader maps). Each is
/// sampled with the main texture's tiling, except the detail map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialMaps {
    /// A tangent-space normal map (green up), read as linear data.
    pub normal: Option<WorldTexture>,
    /// How strong the normal map's bumps are (Unity's `bumpScale`).
    pub normal_scale: f32,
    /// Metallic in red and smoothness in alpha (Unity's `metallicGlossMap`); with it the
    /// material's metallic is the map's and its smoothness scales the map's. With the
    /// specular workflow, the specular colour (rgb) and smoothness (a) instead.
    pub metallic_gloss: Option<WorldTexture>,
    /// Read `metallic_gloss` the glTF way: roughness in green, metallic in blue, both
    /// multiplying the material's values; occlusion in red.
    pub gltf_packing: bool,
    /// Ambient occlusion (green; red with glTF packing), darkening sky light and
    /// reflections only.
    pub occlusion: Option<WorldTexture>,
    pub occlusion_strength: f32,
    /// Multiplies the emission colour.
    pub emission: Option<WorldTexture>,
    /// Extra detail multiplied over the albedo (x2 in gamma space, Unity's
    /// `detailAlbedoMap`), tiled on its own.
    pub detail: Option<WorldTexture>,
    /// The detail map's tiling: scale (xy) and offset (zw).
    pub detail_tiling: [f32; 4],
    /// A mirror's reflection this frame (set by the renderer, not by callers).
    pub reflection: Option<WorldTexture>,
}

impl Default for MaterialMaps {
    fn default() -> Self {
        Self {
            normal: None,
            normal_scale: 1.0,
            metallic_gloss: None,
            gltf_packing: false,
            occlusion: None,
            occlusion_strength: 1.0,
            emission: None,
            detail: None,
            detail_tiling: [1.0, 1.0, 0.0, 0.0],
            reflection: None,
        }
    }
}

/// How a mesh adds light instead of covering what's behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeshGlow {
    /// Lit (or unlit) and opaque or see-through by its colour's alpha.
    #[default]
    None,
    /// Unlit, adds its colour × alpha (glowing shapes).
    Additive,
    /// Additive with soft edges and a fade towards the open end: a light beam.
    Beam,
}

/// A magenta and black checker, drawn wherever a texture is missing (never set, failed
/// to load, or removed), so missing assets stand out instead of passing as white.
pub const MISSING_TEXTURE: u32 = u32::MAX - 1;

/// A soft round spot every renderer keeps as a texture (particles, halos).
pub const DEFAULT_PARTICLE_TEXTURE: u32 = u32::MAX;

/// The built-in meshes, registered by every renderer at [`primitive_id`].
pub const PRIMITIVES: [&str; 6] = ["cube", "sphere", "capsule", "cylinder", "plane", "quad"];
/// Mesh ids from here on are the built-in primitives; scripts use ids below it.
pub const PRIMITIVE_BASE: u32 = 0xFFFF_0000;

/// The mesh id of a built-in primitive by name.
pub fn primitive_id(name: &str) -> Option<u32> {
    PRIMITIVES
        .iter()
        .position(|p| *p == name)
        .map(|i| PRIMITIVE_BASE + i as u32)
}

/// How a camera projects the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Vertical field of view in degrees.
    Perspective { fov_y_degrees: f32 },
    /// Half the view's height in world units (Unity's `orthographicSize`): 2D games.
    Orthographic { half_height: f32 },
}

/// What a camera sees from where: `view_proj` maps world space to clip space.
#[derive(Clone, Copy, Debug)]
pub struct WorldCamera {
    pub view_proj: Mat4,
    /// The camera's position, for sorting see-through things and specular highlights.
    pub position: Vec3,
    /// Which way it looks (its -z).
    pub forward: Vec3,
    pub orthographic: bool,
    pub clear: Color,
}

impl WorldCamera {
    /// A camera at `world` (its transform: looking down its -z) for a viewport of `size`
    /// pixels. Uses the same projections as `Matrix4x4` in `@platypus/engine` (right-handed,
    /// depth 0 to 1).
    pub fn new(
        world: Mat4,
        projection: Projection,
        near: f32,
        far: f32,
        size: (u32, u32),
        clear: Color,
    ) -> Self {
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let (near, far) = (near.max(1e-4), far.max(near.max(1e-4) + 1e-3));
        let proj = match projection {
            Projection::Perspective { fov_y_degrees } => {
                platypus_core::glam::camera::rh::proj::directx::perspective(
                    fov_y_degrees.clamp(1.0, 179.0).to_radians(),
                    aspect,
                    near,
                    far,
                )
            }
            Projection::Orthographic { half_height } => {
                let h = half_height.max(1e-4);
                let w = h * aspect;
                platypus_core::glam::camera::rh::proj::directx::orthographic(
                    -w, w, -h, h, near, far,
                )
            }
        };
        Self {
            view_proj: proj * world.inverse(),
            position: world.w_axis.xyz(),
            forward: (-world.z_axis.xyz()).normalize_or(Vec3::NEG_Z),
            orthographic: matches!(projection, Projection::Orthographic { .. }),
            clear,
        }
    }

    /// A perspective camera with a vertical field of view in degrees.
    pub fn perspective(
        world: Mat4,
        fov_y_degrees: f32,
        near: f32,
        far: f32,
        size: (u32, u32),
        clear: Color,
    ) -> Self {
        Self::new(
            world,
            Projection::Perspective { fov_y_degrees },
            near,
            far,
            size,
            clear,
        )
    }
}

/// A light (Unity's `Light` types).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    /// Like the sun: parallel rays along `direction`, everywhere.
    Directional,
    /// From `position` in all directions, fading out at `range`.
    Point,
    /// A cone from `position` along `direction`, with soft edges between the inner and
    /// outer half-angles (degrees), fading out at `range`.
    Spot {
        inner_degrees: f32,
        outer_degrees: f32,
    },
    /// A spot light shaped as a pyramid (HDRP's Pyramid shape): `outer_degrees` across
    /// its height, `aspect` times as wide (in tangent), its edges softened from
    /// `inner_degrees`. `right` is its width's direction (the light's object's +x). A thin,
    /// wide one is a sheet of light: a scanner's, a laser level's, a light through a slot.
    Pyramid {
        inner_degrees: f32,
        outer_degrees: f32,
        aspect: f32,
        right: Vec3,
    },
    /// A glowing rectangle `width` x `height` metres at `position`, facing (and shining) along
    /// `direction` from its front only, fading out at `range` (Unity's rectangle area light, lit
    /// live here as in HDRP): a window, a light panel, a screen. `right` is its width's direction.
    /// Its diffuse light is the rectangle's exact form factor; shadows from a wide map at its
    /// centre (`M11-AREA-02`).
    Area {
        width: f32,
        height: f32,
        right: Vec3,
    },
    /// A glowing tube `length` metres long and `radius` thick along `axis` (the light's object's
    /// x), shining all round, fading out at `range` (HDRP's tube light): a fluorescent tube, a
    /// neon bar, a lightsaber.
    Tube {
        length: f32,
        radius: f32,
        axis: Vec3,
    },
    /// A glowing disc `radius` metres across at `position`, facing (and shining) along
    /// `direction` from its front only (HDRP's disc light): a ceiling downlight, a round window.
    Disc { radius: f32 },
}

impl LightKind {
    /// The half-angle (degrees) of a cone round the light: a pyramid's corners.
    pub fn bounding_degrees(self) -> f32 {
        match self {
            LightKind::Spot { outer_degrees, .. } => outer_degrees,
            LightKind::Pyramid {
                outer_degrees,
                aspect,
                ..
            } => {
                let t = (outer_degrees.to_radians() / 2.0).tan();
                2.0 * (t * (1.0 + aspect * aspect).sqrt()).atan().to_degrees()
            }
            _ => 360.0,
        }
    }
}

/// The two axes across `dir` the shaders build too (`spot_axes` in world.wgsl): a pyramid's
/// turn about its direction is measured from them.
fn spot_axes(dir: Vec3) -> (Vec3, Vec3) {
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let right = dir.cross(up).normalize_or(Vec3::X);
    (right, right.cross(dir))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub kind: LightKind,
    /// Linear colour already multiplied by the intensity.
    pub color: [f32; 3],
    pub position: Vec3,
    pub direction: Vec3,
    pub range: f32,
    /// Shadows it casts: the first directional light with them (in cascades), and spot
    /// and point lights nearest the main camera up to a budget.
    pub shadows: Option<Shadows>,
    /// The layers it lights (and whose objects cast its shadows), a bit each (Unity's
    /// `cullingMask`).
    pub culling_mask: u32,
    /// How strongly it lights fog with volumetric fog on ([`Fog::volumetric`]): 1 as
    /// bright as it lights surfaces, 0 not at all (HDRP's volumetric multiplier).
    pub volumetric: f32,
    /// An image the light shines through (spot and directional lights; see [`LightCookie`]).
    pub cookie: Option<LightCookie>,
}

/// A light's cookie (Unity's): an image its light passes through, tinting or cutting it, on
/// surfaces and in the fog's light shafts. A spot light's fills its cone the way it points (up the
/// image along the light's up); a directional light's repeats across the world every `size`
/// metres, square on to the light, sliding `scroll` metres a second (cloud shadows); a point
/// light's is a cube, six faces three across and two down (+right, -right, +up, -up, +forward,
/// -forward).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightCookie {
    /// The image (a texture id of [`WorldRenderer::set_texture`]).
    pub texture: u32,
    /// A directional light's repeat in metres.
    pub size: f32,
    /// How far a directional light's cookie slides a second, along the light's right and up.
    pub scroll: [f32; 2],
}

/// Which shadows are drawn at all (Unity's `QualitySettings.shadows`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowQuality {
    /// No shadows.
    Disable,
    /// Soft shadows are drawn hard (one sample).
    HardOnly,
    /// As each light asks.
    #[default]
    All,
}

/// How a light casts shadows (Unity's `LightShadows`: hard or soft) and how dark they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadows {
    /// Filtered edges (3 × 3 PCF) instead of one sample.
    pub soft: bool,
    /// 0 (none) to 1 (fully dark where shadowed).
    pub strength: f32,
    /// How far from the camera this light still casts shadows, in metres (0: as far as
    /// the quality's shadow distance; a spot or point light counts its range, so one
    /// whose lit sphere is wholly past it casts none).
    pub distance: f32,
}

impl Default for Shadows {
    fn default() -> Self {
        Self {
            soft: false,
            strength: 1.0,
            distance: 0.0,
        }
    }
}

/// One mesh drawn in the world.
#[derive(Clone, Copy, Debug)]
pub struct MeshInstance {
    /// A built-in ([`primitive_id`]) or a mesh set with [`WorldRenderer::set_mesh`].
    pub mesh: u32,
    pub model: Mat4,
    /// Linear RGBA, straight alpha.
    pub color: [f32; 4],
    /// Linear light it gives off on its own (not lighting anything else).
    pub emission: [f32; 3],
    /// 0 (matte) to 1 (mirror): 1 - roughness, Unity's name.
    pub smoothness: f32,
    /// 0 (plastic, stone, wood) to 1 (metal: tinted reflections, no diffuse).
    pub metallic: f32,
    /// Ignores lights: just its colour (and emission).
    pub unlit: bool,
    /// Multiplies the colour; `None` is plain colour.
    pub texture: Option<WorldTexture>,
    /// Texture tiling: scale (xy) and offset (zw), Unity's `mainTextureScale` /
    /// `mainTextureOffset` (in its bottom-up UV space).
    pub tiling: [f32; 4],
    pub glow: MeshGlow,
    /// Whether it casts shadows (Unity's `shadowCastingMode` on / off).
    pub cast_shadows: bool,
    /// Reflects the scene exactly in this plane (a planar mirror) instead of the sky.
    pub mirror: Option<Mirror>,
    /// Its object's layer (0 to 31): lights, probes and mirrors with masks skip it.
    pub layer: u8,
    /// Normal, metallic, occlusion, emission and detail maps.
    pub maps: MaterialMaps,
    /// The specular workflow (Unity's "Standard (Specular setup)"): this colour is the
    /// reflectance head-on, and `metallic` is ignored.
    pub specular: Option<[f32; 3]>,
    pub mode: RenderMode,
    /// With [`RenderMode::Cutout`]: alpha below this is a hole.
    pub alpha_cutoff: f32,
    /// Draws its back faces too (leaves, cloth, open meshes), lit from that side.
    pub double_sided: bool,
    /// Dithers away inside this many metres of the camera (0: never): leaf cards at the nose.
    pub near_fade: f32,
    /// A skinned mesh's bones: the first of its matrices in [`WorldView::bones`] and how
    /// many. Its vertices go through them (`model` is then ignored: bones are in world
    /// space).
    pub bones: Option<(u32, u32)>,
    /// Non-zero: report whether it was seen this frame ([`WorldRenderer::seen`]), drawn by a
    /// view or into a shadow map. Animation culling asks.
    pub visibility_key: u32,
    /// LOD cross-fade: the share of its pixels drawn, dithered (1: all). The level fading
    /// in sets `lod_fade_in` so the two levels' pixels never overlap or leave gaps.
    pub lod_fade: f32,
    pub lod_fade_in: bool,
    /// Generated LODs: above 1 keeps finer levels farther away (`MeshRenderer.lodBias`, times
    /// the quality's), and a level always drawn (`forceLodLevel`, -1: picked by size).
    pub lod_bias: f32,
    pub lod_level: i8,
    /// A material drawn with a custom shader ([`WorldRenderer::set_material`]); 0: the standard
    /// shader.
    pub material: u32,
    /// Plays a baked vertex animation ([`WorldRenderer::set_vertex_animation`]): a crowd member
    /// animated in its vertex shaders, with no bones.
    pub vertex_animation: Option<VertexAnimationPlay>,
}

impl Default for MeshInstance {
    fn default() -> Self {
        Self {
            mesh: PRIMITIVE_BASE,
            model: Mat4::IDENTITY,
            color: [1.0; 4],
            emission: [0.0; 3],
            smoothness: 0.5,
            metallic: 0.0,
            unlit: false,
            texture: None,
            tiling: [1.0, 1.0, 0.0, 0.0],
            glow: MeshGlow::None,
            cast_shadows: true,
            mirror: None,
            layer: 0,
            maps: MaterialMaps::default(),
            specular: None,
            mode: RenderMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
            near_fade: 0.0,
            bones: None,
            visibility_key: 0,
            lod_fade: 1.0,
            lod_fade_in: false,
            lod_bias: 1.0,
            lod_level: -1,
            material: 0,
            vertex_animation: None,
        }
    }
}

impl MeshInstance {
    /// `GpuMesh::layer.w`: the LOD dither share in 0..=255, bit 8 for the level fading in, and in
    /// bits 9 to 16 the near fade distance in tenths of a metre (to 25.5 m).
    fn lod_fade_bits(&self) -> u32 {
        (self.lod_fade.clamp(0.0, 1.0) * 255.0).round() as u32
            | (u32::from(self.lod_fade_in) << 8)
            | ((self.near_fade * 10.0).round().clamp(0.0, 255.0) as u32) << 9
    }

    /// Drawn in the see-through pass (blended back to front) rather than the opaque one.
    pub fn blended(&self) -> bool {
        self.glow != MeshGlow::None
            || match self.mode {
                RenderMode::Opaque => self.color[3] < 1.0,
                RenderMode::Cutout => false,
                RenderMode::Fade | RenderMode::Transparent => true,
            }
    }

    /// The textures it's drawn with, as a key for grouping and bind groups.
    fn material_key(&self) -> MaterialKey {
        MaterialKey {
            base: self.texture,
            normal: self.maps.normal,
            metallic_gloss: self.maps.metallic_gloss,
            // The specular colour map holds colours (sRGB); metallic maps hold data.
            metallic_srgb: self.specular.is_some(),
            occlusion: self.maps.occlusion,
            emission: self.maps.emission,
            detail: self.maps.detail,
            reflection: self.maps.reflection,
            custom: self.material,
        }
    }
}

/// The textures a draw binds (group 1): the main texture and a material's maps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct MaterialKey {
    base: Option<WorldTexture>,
    normal: Option<WorldTexture>,
    metallic_gloss: Option<WorldTexture>,
    metallic_srgb: bool,
    occlusion: Option<WorldTexture>,
    emission: Option<WorldTexture>,
    detail: Option<WorldTexture>,
    reflection: Option<WorldTexture>,
    /// A custom material (its values' uniform, binding 8, and its shader's pipelines); 0: none.
    custom: u32,
}

impl MaterialKey {
    fn texture(base: Option<WorldTexture>) -> Self {
        Self {
            base,
            ..Default::default()
        }
    }

    /// Uses the frame's textures (panels, reflections), so its bind group can't be kept.
    fn per_frame(&self) -> bool {
        [
            self.base,
            self.normal,
            self.metallic_gloss,
            self.occlusion,
            self.emission,
            self.detail,
            self.reflection,
        ]
        .iter()
        .any(|t| {
            matches!(
                t,
                Some(WorldTexture::Frame(_) | WorldTexture::Reflection(_))
            )
        })
    }
}

/// One camera's view: where on the target it draws and what it sees.
#[derive(Clone, Debug)]
pub struct WorldView {
    pub camera: WorldCamera,
    /// The part of the target it covers: x, y, width, height from the top-left, 0 to 1.
    pub viewport: [f32; 4],
    pub quads: Vec<WorldQuad>,
    pub meshes: Vec<MeshInstance>,
    pub lights: Vec<Light>,
    /// Linear light everything gets regardless of lights.
    pub ambient: [f32; 3],
    /// Fill the background with the sky ([`WorldRenderer::set_sky`]) instead of the
    /// camera's colour (Unity's skybox clear flag).
    pub skybox: bool,
    /// Draws only what's on the positive side of this plane (`[nx, ny, nz, d]`: kept where
    /// `n · p + d >= 0`), for mirror views.
    pub clip_plane: Option<[f32; 4]>,
    /// Reflection probes in this view's world (rendered for the main view).
    pub probes: Vec<ReflectionProbe>,
    /// FXAA over the whole target after it's drawn, when the main view (the biggest)
    /// asks for it (Unity's camera `antialiasing`).
    pub fxaa: bool,
    /// Post-process passes over this view's picture, in order, after tonemapping and FXAA
    /// ([`PostEffect`]).
    pub post: Vec<PostEffect>,
    /// Draws into this render texture ([`WorldRenderer::set_render_texture`]) instead
    /// of the target (Unity's `Camera.targetTexture`); its viewport is within the texture.
    pub target_texture: Option<u32>,
    /// Skinned meshes' bone matrices (each bone's world matrix times its inverse bind
    /// pose), which their [`MeshInstance::bones`] point into. Shared: views showing one
    /// world share one list, and only the runs of the skinned meshes drawn (in a view or a
    /// shadow map) are sent to the GPU, once a frame.
    pub bones: std::sync::Arc<Vec<Mat4>>,
    /// Draws the editor's ground grid on y = 0 after the opaque meshes: 1 m and 10 m
    /// lines fading with distance, the X axis red and the Z axis blue.
    pub grid: bool,
    /// Gizmo lines (the editor's wire shapes) drawn over everything, a constant width
    /// on screen, faint where something's in front of them.
    pub lines: Vec<GizmoLine>,
    /// Thick lines (`LineRenderer2D`), depth-tested and blended before the see-through
    /// things (so sprites and text show over them). A see-through stroke shows darker where
    /// its segments overlap.
    pub strokes: Vec<Stroke>,
    /// Filled shapes as a triangle list ([`tessellate_fill`]), drawn just before the
    /// strokes so outlines sit on top. Their edges are only as smooth as MSAA makes them.
    pub fills: Vec<FillVertex>,
    /// The shapes those fills and strokes belong to, in drawing order. Empty: all the
    /// fills, then all the strokes.
    pub shapes: Vec<ShapeRun>,
    /// Fog over everything this view draws except its background and the editor's grid
    /// and gizmos (`None`: clear air).
    pub fog: Option<Fog>,
    /// Boxes of fog in their own colours (mist over a pond, a cloud layer), whether or not
    /// there's `fog`; the first [`MAX_FOG_VOLUMES`] count.
    pub fog_volumes: Vec<FogVolume>,
    /// Images projected onto the meshes in boxes (`decals.rs`). Every view of a render draws the
    /// first view's list that has any (the first [`MAX_DECALS`]).
    pub decals: Vec<Decal>,
    /// Whose exposure the view uses (its camera's id): each camera adapts on its own.
    pub exposure_key: u32,
    /// Meshes the host left out because they are out of this view (counted as culled in
    /// [`WorldStats`]).
    pub precull: u32,
    /// A deck of cloud drawn with the background (HDRP's cloud layer): behind everything, so
    /// distance fog doesn't hide it (`None`: none).
    pub clouds: Option<CloudLayer>,
    /// Meshes the host keeps from frame to frame and shares between views (the ones it
    /// shows are listed by place), drawn as if they were at the end of [`Self::meshes`].
    pub shared: SharedMeshes,
    /// Leave out the shared meshes last frame's depth hides (Hi-Z occlusion culling, with GPU
    /// culling, screen views only; Unity's `Camera.useOcclusionCulling`).
    pub occlusion_culling: bool,
}

/// Meshes kept across frames: the host changes only the entries whose renderer or object
/// changed, and each view lists the ones it shows, instead of every view copying every mesh
/// every frame.
#[derive(Clone, Debug, Default)]
pub struct SharedMeshes {
    pub list: std::sync::Arc<Vec<MeshInstance>>,
    /// Per place in `list`: a number the host gives an entry each time it writes it (never
    /// the same twice), so the renderer keeps what it works out from an entry until it changes.
    pub stamps: std::sync::Arc<Vec<u64>>,
    /// The places in `list` this view shows, in drawing order.
    pub shown: Vec<u32>,
}

/// A deck of cloud at an altitude, drawn with the background (HDRP's cloud layer): each pixel
/// of sky looks up to where its ray meets the deck, so the clouds shift as the camera moves
/// under them, and they thin out towards the horizon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudLayer {
    /// The deck's height in metres.
    pub altitude: f32,
    /// About how wide a cloud is, metres.
    pub size: f32,
    /// How much of the sky is cloud, 0 to 1.
    pub coverage: f32,
    pub opacity: f32,
    /// How soft the clouds' edges are, 0 (hard) to 1.
    pub softness: f32,
    /// The clouds' colour (linear; their thick parts are a little darker underneath).
    pub color: [f32; 3],
    /// How far the wind has carried the clouds, metres (x, z).
    pub offset: [f32; 2],
    /// Over about this distance along a ray the clouds fade into the sky, metres.
    pub fade: f32,
}

impl Default for CloudLayer {
    fn default() -> Self {
        Self {
            altitude: 1500.0,
            size: 2000.0,
            coverage: 0.5,
            opacity: 1.0,
            softness: 0.3,
            color: [0.8, 0.8, 0.82],
            offset: [0.0; 2],
            fade: 20000.0,
        }
    }
}

/// How many fog volumes a view draws.
pub const MAX_FOG_VOLUMES: usize = 8;

/// A box of fog (HDRP's local volumetric fog), lined up with the world's axes: `density`
/// per metre inside, thinning to nothing over `blend` metres in from its faces. It covers
/// what's seen through it, the background too, and light shafts light it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogVolume {
    pub centre: Vec3,
    pub half_extents: Vec3,
    pub density: f32,
    /// Linear RGB.
    pub color: [f32; 3],
    pub blend: f32,
    /// An ellipsoid inside the box rather than the box itself (soft round mist).
    pub ellipsoid: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFogVolume {
    /// xyz: centre; w: density.
    centre: [f32; 4],
    /// xyz: half extents; w: the soft edge's depth.
    half: [f32; 4],
    /// rgb: colour; w: 1 for an ellipsoid.
    color: [f32; 4],
}

/// How fog thickens with distance (Unity's `FogMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FogMode {
    /// None at `start`, total at `end`.
    Linear,
    /// `1 - e^(-density × distance)`.
    Exponential,
    /// `1 - e^(-(density × distance)²)`: clear nearby, then closing in (Unity's default).
    #[default]
    ExponentialSquared,
}

/// Fog (Unity's `RenderSettings.fog`): things fade towards `color` the farther they are
/// from the camera. Additive light (glows, beams) fades out instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub mode: FogMode,
    /// Linear RGB.
    pub color: [f32; 3],
    /// The exponential modes' thickness, per metre.
    pub density: f32,
    /// Linear fog: where it begins and where it's total, in metres.
    pub start: f32,
    pub end: f32,
    /// Fog lying low as well, in the same colour.
    pub height: Option<HeightFog>,
    /// Lights shining through the fog: light shafts.
    pub volumetric: Option<VolumetricFog>,
    /// Skip meshes, quads and lights wholly beyond [`Fog::cull_distance`]: the fog hides
    /// them anyway (unless the background isn't the fog's colour: then they'd have shown
    /// as fog-coloured silhouettes).
    pub cull: bool,
}

/// Fog lets through less than this of what's behind it at its cull distance: under one
/// step of an 8-bit colour.
const FOG_OPAQUE: f32 = 1.0 / 255.0;

impl Fog {
    /// How far away the distance fog hides everything (`None`: it never does). Height fog
    /// and fog volumes only add fog, so they never bring anything back.
    pub fn cull_distance(&self) -> Option<f32> {
        let clear = -FOG_OPAQUE.ln();
        let d = match self.mode {
            FogMode::Linear => (self.end > self.start).then_some(self.end)?,
            FogMode::Exponential => clear / self.density,
            FogMode::ExponentialSquared => clear.sqrt() / self.density,
        };
        (d.is_finite() && d > 0.0).then_some(d)
    }
}

/// Light scattered by the fog towards the camera, cut by shadows: shafts where the sun
/// comes through gaps, cones under spot lights. A froxel volume over the view (screen cells
/// by depth slices out to `distance`) adds it up once per view, sampling every light's
/// (hard) shadow map `steps` times per slice; draws read it smoothly filtered. The fog
/// beyond `distance` counts as lit by the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumetricFog {
    /// Scales the scattered light (1: fog lit as brightly as a white surface would be).
    pub intensity: f32,
    /// -1 to 1: positive scatters forward, so looking towards a light shows more (the
    /// Henyey-Greenstein `g`).
    pub anisotropy: f32,
    /// Samples per depth slice (1 to 16): more keep thin cones sampled.
    pub steps: u32,
    /// How far the volume reaches, in metres.
    pub distance: f32,
    /// How much of each colour of light the fog scatters (white: all). It's separate from
    /// the fog's colour, which is how the fog looks in the ambient light: a night fog is
    /// dark, yet glows white under a lamp.
    pub albedo: [f32; 3],
    /// God rays: within this many metres of the camera the sun's shafts are worked out per
    /// pixel from its shadow map, so beams through bars, gaps and leaves keep sharp edges
    /// (the volume's cells would blur them). 0: off, the volume does it all.
    pub sharp_distance: f32,
    /// Samples per pixel for the sharp part (closer together nearer the camera).
    pub sharp_samples: u32,
    /// The volume's detail: 0 low, 1 medium, 2 high, 3 ultra (see `volume::SIZES`).
    pub detail: u8,
    /// How the volume's sampling noise is cleaned up (HDRP's denoising mode).
    pub denoising: Denoising,
    /// With reprojection, how much of each cell comes from earlier frames (Unreal's history
    /// weight, 0.9): higher is smoother, slower to follow a moving sun or camera.
    pub history_weight: f32,
    /// Shadow samples per cell each frame (1 to 8): more is less noise, at that many times
    /// the volume's lighting cost.
    pub samples: u32,
    /// Samples for cells whose view moved this frame (adaptive: the cost only while the
    /// camera moves, when the history counts least).
    pub motion_samples: u32,
}

/// How the light volume's sampling is cleaned up (HDRP's volumetric denoising mode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Denoising {
    /// Each frame stands alone, sampled at each cell's middle: cheapest, beams through fine
    /// patterns step and shimmer.
    None,
    /// Each cell is sampled somewhere new each frame and blended with what it held last
    /// frame (reprojected): smooth beams for one shadow lookup a cell.
    Reprojection,
    /// A blur over a cell's width as the volume is added up (four reads for one).
    Gaussian,
    /// Both: blinds and grates come out as clean haze (the default).
    #[default]
    Both,
}

impl Denoising {
    pub fn temporal(self) -> bool {
        matches!(self, Self::Reprojection | Self::Both)
    }
    pub fn spatial(self) -> bool {
        matches!(self, Self::Gaussian | Self::Both)
    }
}

impl Default for VolumetricFog {
    fn default() -> Self {
        Self {
            intensity: 1.0,
            anisotropy: 0.4,
            steps: 4,
            distance: 50.0,
            albedo: [1.0; 3],
            sharp_distance: 0.0,
            sharp_samples: 32,
            detail: 2,
            denoising: Denoising::Both,
            history_weight: 0.9,
            samples: 1,
            motion_samples: 2,
        }
    }
}

impl Default for Fog {
    /// Unity's defaults.
    fn default() -> Self {
        Self {
            mode: FogMode::ExponentialSquared,
            color: [0.5, 0.5, 0.5],
            density: 0.01,
            start: 0.0,
            end: 300.0,
            height: None,
            volumetric: None,
            cull: true,
        }
    }
}

/// Exponential height fog (Unreal's): `density` per metre at `base_height`, thinning by a
/// factor of e every `1 / falloff` metres above it and thickening below. Unlike distance
/// fog it covers the background too, so the horizon sinks into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightFog {
    pub density: f32,
    pub base_height: f32,
    /// Per metre.
    pub falloff: f32,
}

/// A line segment in the world, for [`WorldView::lines`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GizmoLine {
    pub a: [f32; 3],
    pub b: [f32; 3],
    /// Linear RGBA, straight alpha.
    pub color: [f32; 4],
}

const LINE_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];

/// A thick line segment in the world, for [`WorldView::strokes`]: a capsule `width` world
/// units across, so a run of segments gets round joins and round caps.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Stroke {
    pub a: [f32; 3],
    pub b: [f32; 3],
    /// Full width, in world units.
    pub width: f32,
    /// Linear RGBA, straight alpha.
    pub color: [f32; 4],
}

/// A corner of a filled shape's triangle, for [`WorldView::fills`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct FillVertex {
    pub position: [f32; 3],
    /// Linear RGBA, straight alpha.
    pub color: [f32; 4],
}

const FILL_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];

/// One 2D shape's part of a view's [`WorldView::fills`] and [`WorldView::strokes`]: its fill
/// triangles' vertices and its outline's segments. Shapes draw in order, each fill then its
/// outline, so a later shape covers an earlier one whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeRun {
    pub fills: Range<u32>,
    pub strokes: Range<u32>,
}

const STROKE_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Float32x4];

impl WorldView {
    /// Every mesh of the view: its own, then the shared ones it shows.
    pub fn all_meshes(&self) -> impl Iterator<Item = &MeshInstance> + Clone {
        let list = &self.shared.list;
        self.meshes
            .iter()
            .chain(self.shared.shown.iter().map(move |&i| &list[i as usize]))
    }

    /// How many meshes [`Self::all_meshes`] gives.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len() + self.shared.shown.len()
    }

    /// The `i`th of [`Self::all_meshes`].
    pub fn mesh_at(&self, i: usize) -> &MeshInstance {
        match self.meshes.get(i) {
            Some(m) => m,
            None => &self.shared.list[self.shared.shown[i - self.meshes.len()] as usize],
        }
    }

    /// The view with its shared meshes copied into [`Self::meshes`]: for the passes that
    /// change a view's meshes (render textures, probes, mirrors).
    pub fn flattened(&self) -> WorldView {
        let mut v = self.clone();
        v.meshes = self.all_meshes().cloned().collect();
        v.shared = SharedMeshes::default();
        v
    }

    /// A view of nothing yet (add quads, meshes and lights).
    pub fn new(camera: WorldCamera, viewport: [f32; 4]) -> Self {
        Self {
            camera,
            viewport,
            quads: Vec::new(),
            meshes: Vec::new(),
            lights: Vec::new(),
            ambient: [0.2, 0.2, 0.22],
            skybox: false,
            clip_plane: None,
            probes: Vec::new(),
            fxaa: false,
            post: Vec::new(),
            target_texture: None,
            bones: Default::default(),
            grid: false,
            lines: Vec::new(),
            strokes: Vec::new(),
            fills: Vec::new(),
            shapes: Vec::new(),
            fog: None,
            fog_volumes: Vec::new(),
            decals: Vec::new(),
            exposure_key: 0,
            precull: 0,
            clouds: None,
            shared: SharedMeshes::default(),
            occlusion_culling: false,
        }
    }
}

/// One plane in the world.
#[derive(Clone, Copy, Debug)]
pub struct WorldQuad {
    /// Places the unit quad (-0.5..0.5 in x and y, facing +z) in the world.
    pub model: Mat4,
    /// Linear RGBA, straight alpha (multiplies the texture).
    pub color: [f32; 4],
    /// Multiplies the colour; `None` is plain colour.
    pub texture: Option<WorldTexture>,
    /// The part of the texture shown: origin and size in UV space.
    pub uv: [f32; 4],
    /// Adds light instead of covering what's behind (glows, fire, sparks).
    pub additive: bool,
    /// A 2D sprite: depth-tested against solid geometry but writing no depth, so overlapping
    /// sprites are ordered by `order` (then distance) alone, whatever their tilt.
    pub flat: bool,
    /// Draw order among see-through things: higher draws later (over), whatever the
    /// distance (Unity's `sortingOrder`; meshes are 0).
    pub order: i32,
    /// Its object's layer (0 to 31), for probes' and mirrors' masks.
    pub layer: u8,
}

impl WorldQuad {
    pub fn colored(model: Mat4, color: [f32; 4]) -> Self {
        Self {
            model,
            color,
            texture: None,
            uv: [0.0, 0.0, 1.0, 1.0],
            additive: false,
            flat: false,
            order: 0,
            layer: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuQuad {
    model: [[f32; 4]; 4],
    color: [f32; 4],
    uv: [f32; 4],
    /// x: 1 when the texture holds straight alpha (kept textures) rather than
    /// premultiplied (the frame's, such as rendered UI).
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuMesh {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    color: [f32; 4],
    emission: [f32; 4],
    params: [f32; 4],
    tiling: [f32; 4],
    /// The reflection probe it uses: centre (xyz) and mip count (w, 0: none).
    probe: [f32; 4],
    /// The probe's half extents (xyz) and 1 for box projection (w).
    probe_box: [f32; 4],
    /// x: its layer's bit, for lights' masks; y: which maps it has ([`map_flags`]);
    /// z: its [`RenderMode`] (0 opaque, 1 cutout, 2 fade, 3 transparent).
    layer: [u32; 4],
    /// rgb: the specular colour; w: 1 for the specular workflow.
    specular: [f32; 4],
    /// x: normal map strength; y: occlusion strength; z: alpha cut-off.
    maps: [f32; 4],
    /// The detail map's tiling: scale (xy), offset (zw).
    detail: [f32; 4],
    /// Baked vertex animation (`vertex_animation.rs`): its id (0: none), speed, offset in seconds.
    vat: [f32; 4],
}

/// Bits in `GpuMesh::layer.y` for the maps a mesh has.
mod map_flags {
    pub const NORMAL: u32 = 1;
    pub const METALLIC_GLOSS: u32 = 2;
    pub const GLTF: u32 = 4;
    pub const OCCLUSION: u32 = 8;
    pub const EMISSION: u32 = 16;
    pub const DETAIL: u32 = 32;
}

/// Views with at least this many lights use tiled light lists.
const TILED_LIGHTS_MIN: usize = 8;
/// Decals in a view past which it gets tiles for them (a pixel then tests only its tile's).
const TILED_DECALS_MIN: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    position: [f32; 4],
    direction: [f32; 4],
    color: [f32; 4],
    spot: [f32; 4],
    /// x: the layers it lights.
    mask: [u32; 4],
    /// x: its first shadow matrix (-1: no shadows); y: strength; z: the soft filter's
    /// radius in texels (0: hard); w: a texel's size at 1 m (spot and point lights).
    shadow: [f32; 4],
    /// The cookie's place in the decal atlas (width 0: none).
    cookie: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuGlobals {
    view_proj: [[f32; 4]; 4],
    background: [f32; 4],
    camera: [f32; 4],
    ambient: [f32; 4],
    /// x: the sun's shadow cascades (0: none).
    shadow: [f32; 4],
    /// Each cascade's texel size in metres (for the normal offset).
    cascade_texels: [f32; 4],
    /// Screen pixel to world direction, for the skybox.
    inv_view_proj: [[f32; 4]; 4],
    /// The view's viewport in target pixels: x, y, width, height.
    viewport: [f32; 4],
    /// x: 1 with an environment map; y: its intensity; z: its last mip; w: 1 when ambient
    /// light comes from it.
    env: [f32; 4],
    /// x: 1 to draw the sky as the background; yz: the target's size in pixels.
    flags: [f32; 4],
    /// Fragments where `dot(xyz, p) + w < 0` are dropped (zero: none).
    clip: [f32; 4],
    /// rgb: the fog's colour; w: its mode (0 none, 1 linear, 2 exponential, 3 squared).
    fog: [f32; 4],
    /// x: density; y, z: linear fog's start and end.
    fog_params: [f32; 4],
    /// xyz: the camera's forward axis; w: 1 for orthographic.
    view_dir: [f32; 4],
    /// Height fog: x density, y base height, z falloff, w 1 when on.
    fog_height: [f32; 4],
    /// Light shafts: x intensity, y anisotropy, z samples per slice, w the volume's reach
    /// (0: off).
    fog_volume: [f32; 4],
    /// rgb: the fog's albedo for light shafts.
    fog_albedo: [f32; 4],
    /// God rays: x how far the sun's shafts are worked out per pixel (0: off), y samples.
    fog_sharp: [f32; 4],
    /// x: how many fog volumes follow.
    fog_local: [f32; 4],
    /// x: pre-exposure (world.wgsl's `Globals::exposure`).
    exposure: [f32; 4],
    /// The cloud layer: x altitude, y size, z coverage, w opacity.
    cloud: [f32; 4],
    /// rgb: the clouds' colour; w: softness.
    cloud_color: [f32; 4],
    /// xy: the wind's offset; z: the fade distance; w: 1 when on.
    cloud_move: [f32; 4],
    /// Baked lighting: xyz the first probe's position, w 1 when on (all zero: off).
    bake_min: [f32; 4],
    /// x: 1 / the probe spacing.
    bake_scale: [f32; 4],
    /// xyz: probes along each axis.
    bake_dims: [f32; 4],
    /// Clustered lights: x the tile's edge in pixels, y tiles across, z depth slices (0: this
    /// view loops over every light), w tiles down.
    tiles: [f32; 4],
    /// x: seconds of game time (`WorldRenderer::time`), for shaders.
    time: [f32; 4],
    local_fogs: [GpuFogVolume; MAX_FOG_VOLUMES],
}

impl GpuGlobals {
    fn set_clouds(&mut self, clouds: Option<&CloudLayer>) {
        let Some(c) = clouds else {
            self.cloud_move = [0.0; 4];
            return;
        };
        self.cloud = [
            c.altitude,
            c.size.max(1e-3),
            c.coverage.clamp(0.0, 1.0),
            c.opacity.clamp(0.0, 1.0),
        ];
        let [r, g, b] = c.color.map(|v| v.max(0.0));
        self.cloud_color = [r, g, b, c.softness.clamp(0.01, 1.0)];
        self.cloud_move = [c.offset[0], c.offset[1], c.fade.max(1e-3), 1.0];
    }

    fn set_fog_volumes(&mut self, volumes: &[FogVolume]) {
        let n = volumes.len().min(MAX_FOG_VOLUMES);
        for (gpu, v) in self.local_fogs.iter_mut().zip(&volumes[..n]) {
            let (c, h) = (v.centre, v.half_extents.max(Vec3::splat(1e-3)));
            *gpu = GpuFogVolume {
                centre: [c.x, c.y, c.z, v.density.max(0.0)],
                half: [h.x, h.y, h.z, v.blend.max(0.0)],
                color: [
                    v.color[0],
                    v.color[1],
                    v.color[2],
                    f32::from(u8::from(v.ellipsoid)),
                ],
            };
        }
        self.fog_local = [n as f32, 0.0, 0.0, 0.0];
    }

    fn set_fog(&mut self, fog: Option<&Fog>) {
        let Some(f) = fog else {
            self.fog = [0.0; 4];
            return;
        };
        let mode = match f.mode {
            FogMode::Linear => 1.0,
            FogMode::Exponential => 2.0,
            FogMode::ExponentialSquared => 3.0,
        };
        self.fog = [f.color[0], f.color[1], f.color[2], mode];
        self.fog_params = [f.density.max(0.0), f.start, f.end, 0.0];
        if let Some(h) = f.height {
            self.fog_height = [h.density.max(0.0), h.base_height, h.falloff.max(1e-4), 1.0];
        }
        if let Some(v) = f.volumetric {
            self.fog_volume = [
                v.intensity.max(0.0),
                v.anisotropy.clamp(-0.95, 0.95),
                v.steps.clamp(1, 16) as f32,
                v.distance.max(1e-3),
            ];
            let [r, g, b] = v.albedo.map(|c| c.max(0.0));
            self.fog_albedo = [r, g, b, 0.0];
            self.fog_sharp = [
                v.sharp_distance.max(0.0),
                v.sharp_samples.clamp(4, 128) as f32,
                f32::from(u8::from(v.denoising.spatial())),
                0.0,
            ];
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 4],
}

/// A skinned vertex's bones and weights (a second vertex buffer).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinVertex {
    joints: [u32; 4],
    weights: [f32; 4],
}

const SKIN_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![4 => Uint32x4, 5 => Float32x4];

/// The mesh vertex layout every mesh pipeline uses.
const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4
];

/// Compute-skinned vertices (`skinning.rs`, `M11-SKN-02`): positions in one stream (all shadow
/// passes read), the normal, uv and tangent in another, packed (snorm16 normal and tangent): 36
/// bytes a vertex instead of 48, and the same shaders (the formats unpack to what they read).
const COMPACT_POSITION: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const COMPACT_SHADING: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![1 => Snorm16x4, 2 => Float32x2, 3 => Snorm16x4];

/// The compact streams' layouts: positions, then shading.
fn compact_layouts() -> [wgpu::VertexBufferLayout<'static>; 2] {
    [
        wgpu::VertexBufferLayout {
            array_stride: skinning::POSITION_SIZE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &COMPACT_POSITION,
        },
        wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &COMPACT_SHADING,
        },
    ]
}

/// The mesh pipelines for compute-skinned vertices (their two streams): opaque and see-through
/// (each one- and double-sided), the depth pre-pass and after it, and glowing.
#[derive(Clone)]
struct CompactPipelines {
    opaque: [wgpu::RenderPipeline; 2],
    blend: [wgpu::RenderPipeline; 2],
    depth: [wgpu::RenderPipeline; 2],
    after: [wgpu::RenderPipeline; 2],
    glow: wgpu::RenderPipeline,
}

/// A mesh's buffers on the GPU.
struct MeshBuffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Its levels of detail in `indices`: the full mesh first, then its generated LODs.
    levels: Vec<mesh_lod::LodRange>,
    /// How many vertices it has (compute skinning skins them all).
    vertex_count: u32,
    /// UV space per metre of its surface, for texture streaming (`streaming::uv_density`).
    uv_density: f32,
    /// The local bounding box, for frustum culling.
    bounds: (Vec3, Vec3),
    /// Skinned meshes' bones and weights.
    skin: Option<wgpu::Buffer>,
}

/// A game's surface shader (`shader.rs`): its module and its casters' pipelines (its others are
/// made on first use, per target format).
struct CustomShader {
    module: wgpu::ShaderModule,
    shadows: shader::ShadowPipelines,
    /// The texture slot it reads the scene behind it through (a texture named `scene`).
    scene_slot: Option<usize>,
}

/// A material drawn with a custom shader: which one, and its values' uniform.
struct CustomMaterial {
    shader: u32,
    buffer: wgpu::Buffer,
    /// Its shader's own textures, by slot (`shader::TEXTURE_BINDINGS`; `None`: white).
    textures: [Option<u32>; 2],
}

impl MeshBuffers {
    /// The indices of level `lod` (the coarsest when it has fewer).
    fn range(&self, lod: u8) -> Range<u32> {
        self.levels[usize::from(lod).min(self.levels.len() - 1)].indices()
    }
}

/// What the last frame drew and what culling skipped (every view, mirror and probe
/// face counted), like Unity's rendering statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldStats {
    pub meshes: usize,
    pub culled_meshes: usize,
    pub quads: usize,
    pub culled_quads: usize,
    /// Of the culled meshes and quads, those the fog hid ([`Fog::cull`]).
    pub fog_culled: usize,
    pub lights: usize,
    pub culled_lights: usize,
    /// Shadow map layers drawn (once a frame, shared by every view).
    pub shadow_maps: usize,
    /// Meshes drawn into the shadow maps (once per culling mask of the casting lights):
    /// casters outside every layer are left out.
    pub shadow_casters: usize,
    /// Bone matrices sent to the GPU: only those of the skinned meshes drawn, each run once
    /// however many passes draw it.
    pub bones: usize,
    /// Streamed textures, the bytes of levels they keep on the GPU, and the bytes their draws
    /// asked for (more than kept when over the budget).
    pub streamed_textures: usize,
    pub streamed_bytes: u64,
    pub streamed_wanted: u64,
}

/// Quad, background-fill, opaque-mesh and see-through-mesh pipelines for one format.
#[derive(Clone)]
struct Pipelines {
    quad: wgpu::RenderPipeline,
    /// Additive quads: they light what's behind and hide nothing, so no depth writes.
    quad_glow: wgpu::RenderPipeline,
    /// Additive meshes, seen from inside too (a beam around the camera).
    mesh_glow: wgpu::RenderPipeline,
    fill: wgpu::RenderPipeline,
    /// The editor's ground grid ([`WorldView::grid`]): depth-tested, blended, no writes.
    grid: wgpu::RenderPipeline,
    /// Gizmo lines where they're in front, and (faint) where they're hidden.
    lines: wgpu::RenderPipeline,
    lines_hidden: wgpu::RenderPipeline,
    /// Thick world lines ([`WorldView::strokes`]).
    strokes: wgpu::RenderPipeline,
    /// Filled shapes ([`WorldView::fills`]).
    fills: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    mesh_blend: wgpu::RenderPipeline,
    /// Double-sided materials: both faces drawn.
    mesh_double: wgpu::RenderPipeline,
    mesh_blend_double: wgpu::RenderPipeline,
    /// The depth pre-pass (colour masked off), one- and double-sided, and the main pass's opaque
    /// meshes after it: depth equal or nearer, no writes.
    mesh_depth: [wgpu::RenderPipeline; 2],
    mesh_after: [wgpu::RenderPipeline; 2],
    /// Skinned meshes: opaque, see-through, each one- or double-sided.
    skinned: [wgpu::RenderPipeline; 4],
    /// Compute-skinned meshes' (built only with compute skinning on).
    compact: Option<CompactPipelines>,
}

/// A view's opaque runs, its blended runs (`true`: a mesh) and its lights.
/// Opaque runs, see-through runs, the view's lights in the light buffer, and which of
/// the view's lights those are (culled ones left out).
type ViewRuns = (Vec<Run>, Vec<(bool, Run)>, Range<u32>, Vec<usize>);

/// What groups opaque meshes into one instanced draw: mesh, textures, both faces, cut-out,
/// skinned, reflection probe.
type OpaqueKey = (u32, MaterialKey, bool, bool, bool, Option<u32>);

/// Opaque meshes in a view from which their tests, keys and records are made on the worker pool
/// (`platypus_jobs`); fewer are done in turn.
const PARALLEL_INSTANCES: usize = 2048;

/// Whether shared meshes are culled on the GPU: the device can draw batches from their part of
/// a list, and `PLATYPUS_GPU_CULL` isn't `0` (to compare with the CPU path).
fn gpu_cull_enabled(gpu: &Gpu) -> bool {
    gpu_cull::GpuCull::supported(gpu)
        && std::env::var("PLATYPUS_GPU_CULL").map_or(true, |v| v != "0")
}

/// A mesh's instance record: its matrices, material and maps, the reflection probe it uses (with
/// the probe map's mip count) and its first bone slot plus one (0: rigid).
fn gpu_mesh_record(
    m: &MeshInstance,
    probe: Option<(&ReflectionProbe, u32)>,
    bones: f32,
) -> GpuMesh {
    let normal = Mat3::from_mat4(m.model).inverse().transpose();
    GpuMesh {
        model: m.model.to_cols_array_2d(),
        normal: Mat4::from_mat3(normal).to_cols_array_2d(),
        color: m.color,
        emission: [m.emission[0], m.emission[1], m.emission[2], m.smoothness],
        params: [
            if m.unlit { 1.0 } else { 0.0 },
            match m.glow {
                MeshGlow::None => 0.0,
                MeshGlow::Additive => 1.0,
                MeshGlow::Beam => 2.0,
            },
            m.metallic,
            f32::from(u8::from(m.mirror.is_some())),
        ],
        tiling: m.tiling,
        probe: probe.map_or([0.0; 4], |(p, mips)| {
            [p.position.x, p.position.y, p.position.z, mips as f32]
        }),
        probe_box: probe.map_or([0.0; 4], |(p, _)| {
            let h = p.half_extents;
            [h.x, h.y, h.z, f32::from(u8::from(p.box_projection))]
        }),
        layer: [
            1 << (m.layer & 31),
            [
                (m.maps.normal.is_some(), map_flags::NORMAL),
                (m.maps.metallic_gloss.is_some(), map_flags::METALLIC_GLOSS),
                (m.maps.gltf_packing, map_flags::GLTF),
                (m.maps.occlusion.is_some(), map_flags::OCCLUSION),
                (m.maps.emission.is_some(), map_flags::EMISSION),
                (m.maps.detail.is_some(), map_flags::DETAIL),
            ]
            .iter()
            .filter(|(on, _)| *on)
            .fold(0, |bits, (_, bit)| bits | bit),
            match m.mode {
                RenderMode::Opaque if m.color[3] < 1.0 => 2,
                RenderMode::Opaque => 0,
                RenderMode::Cutout => 1,
                RenderMode::Fade => 2,
                RenderMode::Transparent => 3,
            },
            m.lod_fade_bits(),
        ],
        specular: m.specular.map_or([0.0; 4], |[r, g, b]| [r, g, b, 1.0]),
        maps: [
            m.maps.normal_scale,
            m.maps.occlusion_strength.clamp(0.0, 1.0),
            m.alpha_cutoff,
            bones,
        ],
        detail: m.maps.detail_tiling,
        vat: m.vat_lanes(),
    }
}

impl MeshInstance {
    /// Its baked vertex animation as a record holds it: id (0: none), speed, offset.
    fn vat_lanes(&self) -> [f32; 4] {
        self.vertex_animation.map_or([0.0; 4], |a| {
            // A second bake blended in: its id with the blend as the fraction.
            let next = if a.next > 0 {
                a.next as f32 + a.blend.clamp(0.0, 0.999)
            } else {
                0.0
            };
            [a.id as f32, a.speed, a.offset, next]
        })
    }
}

/// A run of instances drawn with one mesh or texture.
struct Run {
    mesh: Option<u32>,
    /// The mesh's level of detail.
    lod: u8,
    material: MaterialKey,
    /// Both faces drawn.
    double_sided: bool,
    /// Casts shadows with holes where its alpha is below the cut-off.
    cutout: bool,
    /// Drawn through its bones.
    skinned: bool,
    /// Skinned on the GPU this frame: its first vertex in the skinned vertices (`skinning.rs`),
    /// drawn from there as a rigid mesh.
    vertices: Option<u32>,
    /// The reflection probe its meshes use (`None`: the sky).
    probe: Option<u32>,
    /// Additive or flat (sprite) quads: drawn without depth writes.
    glow: bool,
    range: Range<u32>,
}

pub struct WorldRenderer {
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    /// By shader (0: the standard one), colour format and sample count.
    pipelines: HashMap<(u32, wgpu::TextureFormat, u32), Pipelines>,
    /// Multisampled colour targets the main pass resolves from, by size, format, samples.
    msaa_targets: HashMap<((u32, u32), wgpu::TextureFormat, u32), wgpu::TextureView>,
    /// The world's resolution relative to the target (0.25 to 2; Unity URP's `renderScale`):
    /// below 1 is faster and blurrier, above 1 supersamples. Screen UI isn't scaled.
    pub render_scale: f32,
    upscale: Option<upscale::Upscale>,
    /// Anti-aliasing for the main world pass: 1 (off), 2, 4 or 8 samples per pixel
    /// (Unity's `antiAliasing`), lowered to what the GPU supports. Mirrors and probes
    /// render without it.
    pub msaa: u32,
    /// Generated mesh LODs keep this many times more detail (`QualitySettings.lodBias`).
    pub lod_bias: f32,
    /// Texture streaming (`streaming.rs`, `QualitySettings.streamingMipmapsActive`): textures
    /// set from then on keep only the mip levels their draws need on the GPU.
    pub texture_streaming: bool,
    /// What streamed textures may keep on the GPU, bytes.
    pub streaming_budget: u64,
    /// Levels finer (positive) or coarser (negative) than a texel a pixel.
    pub streaming_bias: f32,
    streaming: streaming::Streaming,
    /// Where file textures can be made again (`set_texture_source`): streaming lets their levels go
    /// and streams those loaded before it was on.
    texture_sources: HashMap<u32, std::sync::Arc<dyn streaming::TextureSource>>,
    /// Seconds of game time, which custom shaders read as `g.time.x` (`shader.rs`).
    pub time: f32,
    globals_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    /// Light shafts' froxel volumes, one per view.
    volume: volume::VolumePass,
    shadow_sampler: wgpu::Sampler,
    shadows: shader::ShadowPipelines,
    /// The driver's cache every world pipeline is built through, kept between runs where the
    /// device can (`pipeline_cache.rs`).
    pipeline_cache: Option<wgpu::PipelineCache>,
    /// Games' surface shaders by id (`shader.rs`), and the materials that use them (their
    /// values' uniforms); standard materials bind `no_properties`.
    shaders: rustc_hash::FxHashMap<u32, CustomShader>,
    custom_materials: rustc_hash::FxHashMap<u32, CustomMaterial>,
    no_properties: wgpu::Buffer,
    /// Bone matrices of the frame's drawn skinned meshes, shared by every pass, and what
    /// is in it.
    bones: wgpu::Buffer,
    bone_pack: std::cell::RefCell<bone_pack::BonePack>,
    /// Skinned meshes skinned once a frame on the GPU, for every pass (`skinning.rs`).
    skinning: Option<skinning::ComputeSkin>,
    /// `set_compute_skinning` was called: the frame doesn't decide it any more.
    skinning_by_hand: bool,
    /// Baked vertex animations, one texture for all (`vertex_animation.rs`).
    vat_atlas: vertex_animation::VertexAtlas,
    /// Each bake's box over every frame and the meshes grown to hold it (a bake loaded from a
    /// file learns its meshes as renderers play it).
    vat_meshes: HashMap<u32, vertex_animation::VatMeshes>,
    /// The scene behind see-through surfaces whose shaders read it (`scene_grab.rs`), and this
    /// frame's grab texture when one is made.
    scene_grab: scene_grab::SceneGrab,
    scene_view: Option<wgpu::TextureView>,
    /// Ambient occlusion on the ambient light only (`ambient.rs`), and this frame's texture of it.
    ambient: ambient::Ambient,
    ao_view: Option<wgpu::TextureView>,
    /// The frame's decals and the atlas of their images (`decals.rs`).
    decals: decals::DecalAtlas,
    /// The sun's cascades and the spot / point lights' maps.
    sun_shadows: ShadowArray,
    local_shadows: ShadowArray,
    /// This frame's shadow casting lights and matrices.
    shadow_plan: shadows::ShadowPlan,
    /// The plan's matrices, for the shader.
    shadow_matrices: wgpu::Buffer,
    /// A `GpuGlobals` per shadow layer (its matrix as the view), and the casters.
    shadow_globals: wgpu::Buffer,
    shadow_casters: wgpu::Buffer,
    /// The sun's cascades: 1 to 4 (Unity's `shadowCascades`).
    pub shadow_cascades: u32,
    /// How far from the camera shadows reach (metres; Unity's `shadowDistance`).
    pub shadow_distance: f32,
    /// The shadow map's size in texels.
    pub shadow_resolution: u32,
    /// Which shadows are drawn.
    pub shadow_quality: ShadowQuality,
    /// Soft shadows' filter radius in texels: 1 (3 × 3 samples) or 2 (5 × 5, smoother).
    pub soft_shadow_radius: u32,
    /// Fills environment maps (made on first use).
    env_pass: Option<environment::EnvPass>,
    /// The sky's environment map; a 1-texel black cube until there's a sky.
    env_map: environment::EnvMap,
    sky: Option<Sky>,
    sky_dirty: bool,
    /// Mirrors' reflection textures, by mirror, with their sizes.
    reflection_targets: Vec<Option<(wgpu::TextureView, (u32, u32))>>,
    env_sampler: wgpu::Sampler,
    /// Pixels loop over their screen tile's lights rather than all of a view's (views with
    /// several lights); off only to compare the two.
    pub tiled_lights: bool,
    /// Draw the opaque and cut-out meshes' depth first, so the main pass shades each pixel once
    /// (overdraw of leaf cards, overlapping lights). On; `PLATYPUS_DEPTH_PREPASS=0` turns it off.
    pub depth_prepass: bool,
    /// A one-word buffer bound where a view has no tiled light lists.
    dummy_storage: wgpu::Buffer,
    /// The baked light probes in use ([`WorldRenderer::set_baked`]) and the stand-in bound
    /// when there are none.
    baked: Option<baked::BakedGpu>,
    baked_placeholder: wgpu::TextureView,
    /// How bright reflections and sky light are (Unity's `reflectionIntensity`).
    pub environment_intensity: f32,
    /// Ambient light from the sky (Unity's `ambientMode` skybox) rather than each view's
    /// `ambient` colour, when there's a sky.
    pub ambient_from_sky: bool,
    texture_layout: wgpu::BindGroupLayout,
    /// One `GpuGlobals` per view, `stride` bytes apart (a dynamic offset picks one).
    globals: wgpu::Buffer,
    stride: u64,
    quads: wgpu::Buffer,
    /// The records meshes are drawn with: the shared ones first, kept across frames (written
    /// where they changed), then the frame's own.
    mesh_instances: wgpu::Buffer,
    /// Whether the shared records in `mesh_instances` are those of `shared_cache` (false after
    /// the buffer grew, or a frame without shared meshes wrote its own records over them).
    shared_on_gpu: bool,
    /// Each drawn instance's record in `mesh_instances` (`mesh_index` in the shaders).
    mesh_index: wgpu::Buffer,
    /// 0, 1, 2, ..: the index list of passes whose records are in draw order (shadow casters).
    identity_index: wgpu::Buffer,
    /// Each shadow map layer's GPU-culled list of shared casters (`gpu_cull.rs`).
    shadow_index: wgpu::Buffer,
    /// How many of `identity_index`'s entries are written (the buffer may be larger).
    identity_len: usize,
    /// Every view's gizmo lines (instances of the line pipelines).
    lines: wgpu::Buffer,
    /// Every view's strokes (instances of the stroke pipeline).
    strokes: wgpu::Buffer,
    /// Every view's fill triangles.
    fills: wgpu::Buffer,
    meshes: rustc_hash::FxHashMap<u32, MeshBuffers>,
    /// Copies of the host's shared meshes' boxes, keys and records, kept across frames.
    shared_cache: shared_cache::SharedCache,
    /// Culls the shared meshes on the GPU and draws them indirectly (`None`: the device can't,
    /// or `PLATYPUS_GPU_CULL=0`; the CPU draws them).
    gpu_cull: Option<gpu_cull::GpuCull>,
    /// Occlusion culling's depth pyramid (with GPU culling).
    hiz: Option<hiz::HiZ>,
    /// What the last frame drew and culled.
    stats: WorldStats,
    /// The visibility keys of the meshes the last frame saw, sorted.
    seen: Vec<u32>,
    /// Skinned meshes' world boxes this frame, by (view's bone list, first bone, mesh): the
    /// shadow pass, the sight report and each view's culling ask for the same ones.
    skin_boxes: std::cell::RefCell<HashMap<(usize, u32, u32), Option<WorldBox>>>,
    textures: HashMap<u32, AssetTexture>,
    samplers: HashMap<SamplerKey, wgpu::Sampler>,
    /// Material bind groups made from kept textures only, reused across frames (cleared
    /// when a texture or the texture quality changes).
    material_groups: HashMap<MaterialKey, wgpu::BindGroup>,
    /// Unity's `QualitySettings.anisotropicFiltering`.
    pub anisotropic: Anisotropic,
    /// Top mip levels skipped when sampling kept textures (Unity's
    /// `globalTextureMipmapLimit`: 0 full size, 1 half, 2 quarter, 3 eighth).
    pub texture_mip_limit: u32,
    /// The quality the material groups were made with.
    texture_quality: (Anisotropic, u32),
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    /// Depth buffers by size and sample count (the screen, mirrors and probe faces).
    depth: HashMap<((u32, u32), u32), wgpu::TextureView>,
    /// Reflection probes' cubemaps, by probe id.
    probe_maps: HashMap<u32, environment::EnvMap>,
    /// 2D targets probe faces are drawn into before copying, by face size.
    probe_faces: HashMap<u32, wgpu::TextureView>,
    /// Bloom over every view (`None`: off).
    pub bloom: Option<Bloom>,
    /// Made the first time bloom (or grading) is on.
    bloom_pass: Option<bloom::BloomPass>,
    /// Exposure and tonemapping over every view.
    pub grading: Grading,
    /// Which features run (Unity's URP asset: set per quality level).
    pub pipeline: PipelineAsset,
    /// Lights in real-world units (lux, lumens, nits; a project-wide choice): the world is
    /// pre-exposed by each camera's last exposure, so sunlight stays within the HDR target.
    pub physical_units: bool,
    /// Made the first time a view asks for FXAA.
    fxaa: Option<fxaa::Fxaa>,
    /// Made the first time a view has post-process passes.
    post_chain: Option<post::PostChain>,
    /// Seconds the post-process passes have run for, and the frames (their `post_time()`).
    post_time: f32,
    post_frame: u32,
}

/// A depth texture array of shadow maps: one view of it all to sample, one per layer to
/// draw into.
struct ShadowArray {
    view: wgpu::TextureView,
    layers: Vec<wgpu::TextureView>,
    res: u32,
}

impl ShadowArray {
    fn new(gpu: &Gpu, label: &str, res: u32, layers: u32) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: res,
                height: res,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            layers: (0..layers)
                .map(|l| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: l,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect(),
            res,
        }
    }
}

/// A texture the renderer keeps: views reading it as colour (sRGB) and as data
/// (linear, for normal and metallic maps), and its sampling settings.
struct AssetTexture {
    srgb: wgpu::TextureView,
    linear: wgpu::TextureView,
    /// A render texture's view to draw into (its only mip).
    target: Option<wgpu::TextureView>,
    filter: TextureFilter,
    wrap: TextureWrap,
    anisotropy: u16,
    size: (u32, u32),
}

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl WorldRenderer {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("world.wgsl"));
        // Pipelines built in earlier runs, where they are kept (`pipeline_cache.rs`).
        let pipeline_cache = pipeline_cache::open(gpu);
        pipeline_cache::share(&gpu.device, pipeline_cache.as_ref());
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world globals"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    // The fog volume's compute pass reads it too.
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT
                        .union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<GpuGlobals>() as u64
                        ),
                    },
                    count: None,
                },
                storage_entry(1, wgpu::ShaderStages::VERTEX),
                storage_entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT),
                storage_entry(
                    3,
                    wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                ),
                // Skinned meshes' bone matrices.
                storage_entry(4, wgpu::ShaderStages::VERTEX),
                // Tiled lights: each tile's range into the list, then the list (the fragment
                // stage has four storage buffers to spend: meshes, lights, this and the shadows').
                storage_entry(5, wgpu::ShaderStages::FRAGMENT),
                // Each drawn instance's record in `meshes` (vertex stage only).
                storage_entry(6, wgpu::ShaderStages::VERTEX),
                // Baked vertex animations (`vertex_animation.rs`), read by vertex shaders.
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // The frame's decals (a uniform: the fragment stage's storage buffers are spent)
                // and their images' atlas (`decals.rs`).
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    // Cookies tint the fog volume's light too (`M11-COOKIE-03`). Two layers: the
                    // colour atlas and the decals' normal maps (`M11-DCL-04`).
                    visibility: wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                // The view's ambient occlusion (`ambient.rs`, `M11-AO-02`; white without it).
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        // A draw's textures: the main one and its sampler, then the material's maps
        // (normal, metallic / specular, occlusion, emission, detail) and a mirror's
        // reflection.
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world material"),
            entries: &[
                texture_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
                texture_entry(5),
                texture_entry(6),
                texture_entry(7),
                // A custom shader's material values (`shader.rs`), read by `vertex` and `surface`.
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // A custom shader's own two textures (`shader::TEXTURE_BINDINGS`), for `vertex`
                // (a height map) and `surface` alike.
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ..texture_entry(shader::TEXTURE_BINDINGS[0])
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ..texture_entry(shader::TEXTURE_BINDINGS[1])
                },
            ],
        });
        // Shadows and lights reach the fog volume's compute pass too.
        let lit = wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE);
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world shadows"),
            entries: &[
                // The sun's cascades.
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: lit,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                // Spot and point lights' maps.
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: lit,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                // Their matrices.
                storage_entry(5, lit),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: lit,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                // The environment cube, for reflections, sky light and the skybox.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: lit,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: lit,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // Baked light probes.
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: lit,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let volume = volume::VolumePass::new(device, &module, &globals_layout, &shadow_layout);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&texture_layout),
                Some(&shadow_layout),
                Some(&volume.read_layout),
            ],
            immediate_size: 0,
        });
        let shadows = shader::ShadowPipelines::new(
            device,
            &module,
            &globals_layout,
            &texture_layout,
            false,
            pipeline_cache.as_ref(),
        );
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("world shadows"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment);
        let stride = (std::mem::size_of::<GpuGlobals>() as u64).div_ceil(align) * align;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("world"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("world white"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            white.size(),
        );
        let mut renderer = Self {
            layout,
            module,
            pipelines: HashMap::new(),
            globals_layout,
            shadow_layout,
            shadow_sampler,
            shadows,
            pipeline_cache,
            shaders: Default::default(),
            custom_materials: Default::default(),
            no_properties: {
                let b = Self::buffer(
                    gpu,
                    "world material properties (none)",
                    shader::PROPERTIES_SIZE as u64,
                    wgpu::BufferUsages::UNIFORM,
                );
                gpu.queue
                    .write_buffer(&b, 0, &[0u8; shader::PROPERTIES_SIZE]);
                b
            },
            bones: Self::storage::<[[f32; 4]; 4]>(gpu, "world bones", 16),
            bone_pack: Default::default(),
            skinning: skinning::enabled().then(|| skinning::ComputeSkin::new(gpu)),
            skinning_by_hand: false,
            vat_atlas: vertex_animation::VertexAtlas::new(gpu),
            vat_meshes: HashMap::new(),
            scene_grab: scene_grab::SceneGrab::new(gpu),
            scene_view: None,
            ambient: ambient::Ambient::new(gpu),
            ao_view: None,
            decals: decals::DecalAtlas::new(gpu),
            sun_shadows: ShadowArray::new(gpu, "sun shadows", 1, 1),
            local_shadows: ShadowArray::new(gpu, "light shadows", 1, 1),
            shadow_plan: shadows::ShadowPlan::default(),
            shadow_matrices: Self::storage::<[[f32; 4]; 4]>(gpu, "shadow matrices", 8),
            shadow_globals: Self::buffer(
                gpu,
                "shadow globals",
                stride * 8,
                wgpu::BufferUsages::UNIFORM,
            ),
            shadow_casters: Self::storage::<GpuMesh>(gpu, "shadow casters", 64),
            shadow_cascades: 1,
            shadow_distance: 25.0,
            shadow_resolution: 2048,
            shadow_quality: ShadowQuality::All,
            soft_shadow_radius: 1,
            env_pass: None,
            env_map: environment::EnvMap::new(gpu, 1),
            sky: None,
            sky_dirty: false,
            reflection_targets: Vec::new(),
            volume,
            env_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("environment"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            tiled_lights: true,
            depth_prepass: std::env::var("PLATYPUS_DEPTH_PREPASS").map_or(true, |v| v != "0"),
            dummy_storage: Self::storage::<u32>(gpu, "world dummy", 1),
            baked: None,
            baked_placeholder: baked::placeholder(gpu),
            environment_intensity: 1.0,
            ambient_from_sky: true,
            texture_layout,
            globals: Self::buffer(
                gpu,
                "world globals",
                stride * 4,
                wgpu::BufferUsages::UNIFORM,
            ),
            stride,
            quads: Self::storage::<GpuQuad>(gpu, "world quads", 64),
            mesh_instances: Self::storage::<GpuMesh>(gpu, "world meshes", 64),
            shared_on_gpu: false,
            mesh_index: Self::storage::<u32>(gpu, "world mesh index", 64),
            identity_index: Self::storage::<u32>(gpu, "identity index", 0),
            shadow_index: Self::storage::<u32>(gpu, "shadow index", 0),
            identity_len: 0,
            lines: Self::buffer(gpu, "world gizmo lines", 4096, wgpu::BufferUsages::VERTEX),
            strokes: Self::buffer(gpu, "world strokes", 4096, wgpu::BufferUsages::VERTEX),
            fills: Self::buffer(gpu, "world fills", 4096, wgpu::BufferUsages::VERTEX),
            meshes: Default::default(),
            shared_cache: Default::default(),
            gpu_cull: gpu_cull_enabled(gpu).then(|| gpu_cull::GpuCull::new(gpu)),
            hiz: gpu_cull_enabled(gpu).then(|| hiz::HiZ::new(gpu)),
            stats: WorldStats::default(),
            seen: Vec::new(),
            skin_boxes: Default::default(),
            textures: HashMap::new(),
            samplers: HashMap::new(),
            material_groups: HashMap::new(),
            anisotropic: Anisotropic::Enable,
            texture_mip_limit: 0,
            texture_quality: (Anisotropic::Enable, 0),
            sampler,
            white: white.create_view(&Default::default()),
            depth: HashMap::new(),
            msaa_targets: HashMap::new(),
            msaa: 1,
            lod_bias: 1.0,
            texture_streaming: false,
            streaming_budget: 512 << 20,
            streaming_bias: 0.0,
            streaming: streaming::Streaming::default(),
            texture_sources: HashMap::new(),
            time: 0.0,
            render_scale: 1.0,
            upscale: None,
            probe_maps: HashMap::new(),
            probe_faces: HashMap::new(),
            bloom: None,
            bloom_pass: None,
            grading: Grading::default(),
            pipeline: PipelineAsset::default(),
            physical_units: false,
            fxaa: None,
            post_chain: None,
            post_time: 0.0,
            post_frame: 0,
        };
        for (i, name) in PRIMITIVES.iter().enumerate() {
            let data = primitive(name).expect("built in");
            renderer.set_mesh(gpu, PRIMITIVE_BASE + i as u32, &data);
        }
        renderer.set_texture(gpu, DEFAULT_PARTICLE_TEXTURE, &texture::soft_spot(64));
        renderer.set_texture(gpu, MISSING_TEXTURE, &texture::missing());
        renderer.set_mesh(gpu, BEAM_MESH, &mesh::beam());
        renderer
    }

    fn buffer(gpu: &Gpu, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.max(16),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn storage<T>(gpu: &Gpu, label: &str, count: usize) -> wgpu::Buffer {
        Self::buffer(
            gpu,
            label,
            (count.max(1) * std::mem::size_of::<T>()) as u64,
            wgpu::BufferUsages::STORAGE,
        )
    }

    /// Puts the frame's records in `mesh_instances`: the first `shared_len` are the shared
    /// copies, written only where they changed (all of them after the buffer grew or was
    /// written over), then the frame's own.
    fn upload_meshes(&mut self, gpu: &Gpu, shared_len: usize, own: &[GpuMesh]) {
        let size = std::mem::size_of::<GpuMesh>();
        let total = shared_len + own.len();
        if (self.mesh_instances.size() as usize) < total * size {
            self.mesh_instances =
                Self::storage::<GpuMesh>(gpu, "world meshes", total.next_power_of_two());
            self.shared_on_gpu = false;
            if shared_len > 0 {
                let records = &self.shared_cache.records;
                gpu.queue
                    .write_buffer(&self.mesh_instances, 0, bytemuck::cast_slice(records));
                self.shared_on_gpu = true;
            }
        }
        // Own records written at the start cover the shared ones: they go up again next time.
        if shared_len == 0 && !own.is_empty() {
            self.shared_on_gpu = false;
        }
        if !own.is_empty() {
            gpu.queue.write_buffer(
                &self.mesh_instances,
                (shared_len * size) as u64,
                bytemuck::cast_slice(own),
            );
        }
    }

    /// Brings the shared records at the start of `mesh_instances` up to date: the runs of places
    /// that changed, or all of them when the buffer grew or was written over.
    fn upload_shared(&mut self, gpu: &Gpu, changed: &[Range<usize>]) {
        let size = std::mem::size_of::<GpuMesh>();
        let records = &self.shared_cache.records;
        if records.is_empty() {
            return;
        }
        if (self.mesh_instances.size() as usize) < records.len() * size {
            self.mesh_instances =
                Self::storage::<GpuMesh>(gpu, "world meshes", records.len().next_power_of_two());
            self.shared_on_gpu = false;
        }
        if self.shared_on_gpu {
            for range in changed {
                gpu.queue.write_buffer(
                    &self.mesh_instances,
                    (range.start * size) as u64,
                    bytemuck::cast_slice(&records[range.clone()]),
                );
            }
        } else {
            gpu.queue
                .write_buffer(&self.mesh_instances, 0, bytemuck::cast_slice(records));
        }
        self.shared_on_gpu = true;
    }

    /// Makes the identity index list (0, 1, 2, ..) at least `n` long: written once per growth.
    fn grow_identity(&mut self, gpu: &Gpu, n: usize) {
        if self.identity_len >= n.max(1) {
            return;
        }
        let len = n.max(1).next_power_of_two();
        let ids: Vec<u32> = (0..len as u32).collect();
        self.identity_index = Self::storage::<u32>(gpu, "identity index", len);
        gpu.queue
            .write_buffer(&self.identity_index, 0, bytemuck::cast_slice(&ids));
        self.identity_len = len;
    }

    /// [`Self::upload`] with room for `room` more elements after `data` (written by the GPU).
    fn upload_with_room<T: Pod>(
        gpu: &Gpu,
        buffer: &mut wgpu::Buffer,
        label: &str,
        data: &[T],
        room: usize,
    ) {
        let need = ((data.len() + room) * std::mem::size_of::<T>()) as u64;
        if buffer.size() < need {
            *buffer = Self::storage::<T>(gpu, label, (data.len() + room).next_power_of_two());
        }
        Self::upload(gpu, buffer, label, data);
    }

    /// Uploads `data` to `buffer`, growing it first if it's too small.
    fn upload<T: Pod>(gpu: &Gpu, buffer: &mut wgpu::Buffer, label: &str, data: &[T]) {
        let bytes = std::mem::size_of_val(data) as u64;
        if buffer.size() < bytes {
            *buffer = Self::storage::<T>(gpu, label, data.len().next_power_of_two());
        }
        if !data.is_empty() {
            gpu.queue
                .write_buffer(buffer, 0, bytemuck::cast_slice(data));
        }
    }

    /// Sets (or replaces) a mesh scripts can draw by `id` (below [`PRIMITIVE_BASE`]).
    /// Incomplete data gets normals and texture coordinates made up; invalid data is
    /// refused.
    pub fn set_mesh(&mut self, gpu: &Gpu, id: u32, data: &MeshData) -> bool {
        let data = data.clone().complete();
        if !data.is_valid() || data.indices.is_empty() {
            return false;
        }
        let vertices: Vec<Vertex> = (0..data.positions.len())
            .map(|i| Vertex {
                position: data.positions[i],
                normal: data.normals[i],
                uv: data.uvs[i],
                tangent: data.tangents[i],
            })
            .collect();
        let make = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
            let buffer = Self::buffer(gpu, label, bytes.len() as u64, usage);
            gpu.queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        let bounds = cull::bounds(&data.positions).unwrap_or_default();
        let (indices, levels) =
            mesh_lod::pack_levels(&data.indices, &data.lods, (bounds.1 - bounds.0).length());
        // Compute skinning reads a skinned mesh's vertices (`skinning.rs`).
        let skinned_storage = if data.joints.is_empty() {
            wgpu::BufferUsages::empty()
        } else {
            wgpu::BufferUsages::STORAGE
        };
        self.meshes.insert(
            id,
            MeshBuffers {
                vertices: make(
                    "mesh vertices",
                    bytemuck::cast_slice(&vertices),
                    wgpu::BufferUsages::VERTEX | skinned_storage,
                ),
                indices: make(
                    "mesh indices",
                    bytemuck::cast_slice(&indices),
                    wgpu::BufferUsages::INDEX,
                ),
                levels,
                vertex_count: vertices.len() as u32,
                bounds,
                uv_density: streaming::uv_density(&data.positions, &data.uvs, &data.indices),
                skin: (!data.joints.is_empty()).then(|| {
                    let skin: Vec<SkinVertex> = data
                        .joints
                        .iter()
                        .zip(&data.weights)
                        .map(|(j, w)| SkinVertex {
                            joints: j.map(u32::from),
                            weights: *w,
                        })
                        .collect();
                    make(
                        "mesh skin",
                        bytemuck::cast_slice(&skin),
                        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
                    )
                }),
            },
        );
        true
    }

    pub fn remove_mesh(&mut self, id: u32) {
        if id < PRIMITIVE_BASE {
            self.meshes.remove(&id);
        }
    }

    /// Whether shared meshes are culled on the GPU and drawn indirectly (`gpu_cull.rs`).
    pub fn gpu_culling(&self) -> bool {
        self.gpu_cull.is_some()
    }

    /// Sets (or replaces) a game's surface shader `id` (above 0) from its WGSL (`path` names it in
    /// errors), giving its properties. A shader that fails leaves the one before in place.
    pub fn set_shader(
        &mut self,
        gpu: &Gpu,
        id: u32,
        source: &str,
        path: &str,
    ) -> Result<Vec<shader::ShaderProperty>, String> {
        if id == 0 {
            return Err("shader id 0 is the standard shader".into());
        }
        let properties = shader::shader_info(source, path)?;
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(path),
                source: wgpu::ShaderSource::Wgsl(shader::compose(source).into()),
            });
        let shadows = shader::ShadowPipelines::new(
            &gpu.device,
            &module,
            &self.globals_layout,
            &self.texture_layout,
            true,
            self.pipeline_cache.as_ref(),
        );
        // A texture named `scene` reads what is behind the surface (`scene_grab.rs`).
        let scene_slot = shader::texture_names(source)
            .iter()
            .position(|n| n.as_deref() == Some("scene"));
        self.shaders.insert(
            id,
            CustomShader {
                module,
                shadows,
                scene_slot,
            },
        );
        self.pipelines.retain(|k, _| k.0 != id);
        // Built now for the targets drawn to so far, not when it first shows.
        let targets: Vec<(wgpu::TextureFormat, u32)> = self
            .pipelines
            .keys()
            .filter(|k| k.0 == 0)
            .map(|k| (k.1, k.2))
            .collect();
        for (format, samples) in targets {
            self.pipelines(gpu, format, samples, id);
        }
        Ok(properties)
    }

    /// Writes the pipelines built so far to the cache file, for the next run (where kept:
    /// [`pipeline_cache::set_folder`]). Whether it did.
    pub fn save_pipeline_cache(&self, gpu: &Gpu) -> bool {
        self.pipeline_cache
            .as_ref()
            .is_some_and(|c| pipeline_cache::save(gpu, c))
    }

    /// Sets baked vertex animation `id` (1 to 4095) of `mesh` (`vertex_animation.rs`): instances
    /// of the mesh that play it ([`MeshInstance::vertex_animation`]) animate in their vertex
    /// shaders. The mesh's box grows to hold every frame (culling stays right for them). False when
    /// it isn't valid or doesn't fit.
    pub fn set_vertex_animation(
        &mut self,
        gpu: &Gpu,
        id: u32,
        mesh: u32,
        data: &VertexAnimationData,
    ) -> bool {
        if !self.vat_atlas.set(gpu, id, data) {
            return false;
        }
        let entry = self.vat_meshes.entry(id).or_default();
        entry.bounds = data.bounds();
        if mesh != 0 && !entry.meshes.contains(&mesh) {
            entry.meshes.push(mesh);
        }
        for m in entry.meshes.clone() {
            self.grow_for_bake(id, m);
        }
        true
    }

    /// Mesh `mesh` plays bake `id` (one loaded from a file, set with mesh 0): its box grows to hold
    /// the bake's frames, now or once the bake is set (`M11-VAT-03`).
    pub fn play_vertex_animation_on(&mut self, id: u32, mesh: u32) {
        let entry = self.vat_meshes.entry(id).or_default();
        if !entry.meshes.contains(&mesh) {
            entry.meshes.push(mesh);
            self.grow_for_bake(id, mesh);
        }
    }

    fn grow_for_bake(&mut self, id: u32, mesh: u32) {
        let bounds = self.vat_meshes.get(&id).and_then(|e| e.bounds);
        if let (Some(m), Some((lo, hi))) = (self.meshes.get_mut(&mesh), bounds) {
            m.bounds = (m.bounds.0.min(lo), m.bounds.1.max(hi));
            // Kept boxes of the shared entries are made again with it.
            self.shared_cache.forget();
        }
    }

    /// Whether baked vertex animation `id` is set.
    pub fn has_vertex_animation(&self, id: u32) -> bool {
        self.vat_atlas.has(id)
    }

    /// Skins skinned meshes once a frame in a compute pass for every pass to draw, or (the default;
    /// `PLATYPUS_COMPUTE_SKIN=1` starts it on) in each pass's vertex shader (`skinning.rs` says
    /// when each pays).
    pub fn set_compute_skinning(&mut self, gpu: &Gpu, on: bool) {
        self.skinning_by_hand = true;
        if on != self.skinning.is_some() {
            self.skinning = on.then(|| skinning::ComputeSkin::new(gpu));
            // The pipeline sets are made again with (or without) the compact ones.
            self.pipelines.clear();
        }
    }

    /// Whether skinned meshes are skinned in a compute pass ([`Self::set_compute_skinning`]).
    pub fn compute_skinning(&self) -> bool {
        self.skinning.is_some()
    }

    /// Turns compute skinning on where it pays (`M11-SKN-02`): when the frame's skinned meshes are
    /// drawn by many passes (its views, each shadow layer: a cascade, a point light's six faces),
    /// each of which would skin them again; off again when they are few. Not when it was set by
    /// hand ([`Self::set_compute_skinning`]) or `PLATYPUS_COMPUTE_SKIN` forces it.
    fn decide_compute_skinning(&mut self, gpu: &Gpu, views: &[WorldView]) {
        if self.skinning_by_hand || skinning::forced().is_some() {
            return;
        }
        // How much skinning a pass does: every skinned mesh of the views, its vertices.
        let vertices: usize = views
            .iter()
            .flat_map(|v| v.meshes.iter().filter(|m| m.bones.is_some()))
            .map(|m| {
                self.meshes
                    .get(&m.mesh)
                    .map_or(0, |b| b.vertex_count as usize)
            })
            .sum();
        let skinned = vertices > 0;
        let passes = if skinned {
            // Last frame's cascades (the plan for this one isn't made yet).
            let cascades = self.shadow_plan.cascades.max(1) as usize;
            let layers: usize = views
                .first()
                .map(|v| {
                    v.lights
                        .iter()
                        .filter(|l| l.shadows.is_some())
                        .map(|l| match l.kind {
                            LightKind::Directional => cascades,
                            LightKind::Point => 6,
                            _ => 1,
                        })
                        .sum()
                })
                .unwrap_or(0);
            views.len() + layers
        } else {
            0
        };
        let want = skinning::wanted(passes, vertices, self.skinning.is_some());
        if want != self.skinning.is_some() {
            self.skinning = want.then(|| skinning::ComputeSkin::new(gpu));
            self.pipelines.clear();
        }
    }

    /// Skins on the GPU the meshes placed since the last pass, at the start of a pass's commands
    /// (`skinning.rs`); the bones must be uploaded.
    fn encode_skinning(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder) {
        let (Some(skin), meshes) = (self.skinning.as_mut(), &self.meshes) else {
            return;
        };
        skin.encode(gpu, encoder, &self.bones, |id| {
            let m = meshes.get(&id)?;
            Some((&m.vertices, m.skin.as_ref()?))
        });
    }

    /// Where a skinned mesh a pass draws has its vertices once skinned on the GPU (placed the first
    /// time a pass asks; none when compute skinning is off: it skins in its vertex shader).
    fn skinned_vertices(&self, bones: &[Mat4], m: &MeshInstance) -> Option<u32> {
        let skin = self.skinning.as_ref()?;
        let run = m.bones?;
        let mesh = self.meshes.get(&m.mesh).filter(|b| b.skin.is_some())?;
        let bone = self.bone_pack.borrow_mut().place(bones, run);
        skin.place(m.mesh, bone, mesh.vertex_count)
    }

    /// How many pipeline sets have been built (one per shader and target), for knowing when the
    /// pipeline cache has something new.
    pub fn built_pipelines(&self) -> usize {
        self.pipelines.len()
    }

    /// Builds the pipelines a target of `format` with `samples` will draw with (the standard
    /// shader's and every custom shader's) now, so the first frames don't stop to build them.
    pub fn warm_up(&mut self, gpu: &Gpu, format: wgpu::TextureFormat, samples: u32) {
        let samples = Self::supported_samples(gpu, format, samples);
        let mut shaders: Vec<u32> = self.shaders.keys().copied().collect();
        shaders.push(0);
        for shader in shaders {
            self.pipelines(gpu, format, samples, shader);
        }
    }

    /// Drops shader `id`: its materials draw with the standard shader.
    pub fn remove_shader(&mut self, id: u32) {
        self.shaders.remove(&id);
        self.pipelines.retain(|k, _| k.0 != id);
    }

    /// Sets custom material `id` (above 0): drawn with `shader` and its values (packed by
    /// [`shader::pack`]); meshes use it through [`MeshInstance::material`].
    pub fn set_material(
        &mut self,
        gpu: &Gpu,
        id: u32,
        shader: u32,
        values: &[u8],
        textures: [Option<u32>; 2],
    ) {
        if id == 0 {
            return;
        }
        let mut bytes = [0u8; shader::PROPERTIES_SIZE];
        let n = values.len().min(bytes.len());
        bytes[..n].copy_from_slice(&values[..n]);
        match self.custom_materials.get_mut(&id) {
            Some(m) => {
                m.shader = shader;
                gpu.queue.write_buffer(&m.buffer, 0, &bytes);
                if m.textures != textures {
                    m.textures = textures;
                    // Kept bind groups of this key bound the old textures.
                    self.material_groups.retain(|k, _| k.custom != id);
                }
            }
            None => {
                let buffer = Self::buffer(
                    gpu,
                    "world material properties",
                    shader::PROPERTIES_SIZE as u64,
                    wgpu::BufferUsages::UNIFORM,
                );
                gpu.queue.write_buffer(&buffer, 0, &bytes);
                self.custom_materials.insert(
                    id,
                    CustomMaterial {
                        shader,
                        buffer,
                        textures,
                    },
                );
                // Kept bind groups of this key bound the empty values.
                self.material_groups.retain(|k, _| k.custom != id);
            }
        }
    }

    /// Drops custom material `id`: meshes still naming it draw with the standard shader.
    pub fn remove_material(&mut self, id: u32) {
        if self.custom_materials.remove(&id).is_some() {
            self.material_groups.retain(|k, _| k.custom != id);
        }
    }

    /// The shader a material key draws with (0: the standard one, also for a material whose
    /// shader isn't set).
    /// The texture slot through which custom material `custom`'s shader reads the scene behind.
    fn scene_slot(&self, custom: u32) -> Option<usize> {
        let m = self.custom_materials.get(&custom)?;
        self.shaders.get(&m.shader)?.scene_slot
    }

    fn shader_of(&self, key: &MaterialKey) -> u32 {
        match self.custom_materials.get(&key.custom) {
            Some(m) if self.shaders.contains_key(&m.shader) => m.shader,
            _ => 0,
        }
    }

    /// The casters' pipelines of shader `id`.
    fn shadows_of(&self, id: u32) -> &shader::ShadowPipelines {
        self.shaders.get(&id).map_or(&self.shadows, |s| &s.shadows)
    }

    /// Where the GPU cull puts each batch's levels of detail.
    fn slot_layout(&self) -> gpu_cull::SlotLayout {
        gpu_cull::SlotLayout::new(&self.shared_cache, |mesh| {
            self.meshes.get(&mesh).map(|m| m.levels.as_slice())
        })
    }

    /// How a view picks generated LODs.
    /// The shared entries the last frame's GPU cull kept for its views (read back from the
    /// GPU; `None` without GPU culling). For tests.
    #[doc(hidden)]
    pub fn gpu_culled_drawn(&self, gpu: &Gpu) -> Option<u64> {
        self.gpu_cull.as_ref().map(|c| c.drawn(gpu))
    }

    /// What view `index` (`view`) culls occluded entries with: last frame's pyramid when it was
    /// made from the same camera, viewport and target size and the camera has hardly moved since
    /// (a moved camera would test against what it saw before) (`M11-GPU-07`).
    fn occlusion_source(
        &self,
        index: usize,
        view: &WorldView,
        size: (u32, u32),
        final_pass: bool,
    ) -> Option<hiz::Source> {
        if !view.occlusion_culling || !final_pass {
            return None;
        }
        let now = hiz::Source {
            key: view.exposure_key,
            viewport: view.viewport,
            view_proj: view.camera.view_proj,
        };
        let s = self.hiz.as_ref()?.source_for(index, &now, size)?;
        let moved = s
            .view_proj
            .to_cols_array()
            .iter()
            .zip(now.view_proj.to_cols_array())
            .any(|(a, b)| (a - b).abs() > OCCLUSION_STILL);
        (!moved).then_some(s)
    }

    fn lod_pick(&self, camera: &WorldCamera) -> mesh_lod::LodPick {
        mesh_lod::LodPick::new(camera, mesh_lod::MESH_LOD_ERROR, self.lod_bias)
    }

    /// What the last [`WorldRenderer::render_views`] drew and what culling skipped.
    pub fn stats(&self) -> WorldStats {
        self.stats
    }

    /// The [`MeshInstance::visibility_key`]s of the meshes the last frame saw (sorted, once
    /// each): in a view's frustum (and not past its fog's cull distance), or a shadow caster
    /// inside a shadow map's volume whose shadow can fall in a view (`shadow_reaches`). Skinned
    /// meshes are judged by their bind-pose box under every bone (a box that holds them, larger
    /// than they are).
    pub fn seen(&self) -> &[u32] {
        &self.seen
    }

    /// [`Self::seen`], emptied: a frame that draws no world reports nothing seen.
    pub fn take_seen(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.seen)
    }

    /// Works out [`Self::seen`] for these views, after the shadow plan is made.
    fn note_seen(&mut self, views: &[WorldView]) {
        self.seen.clear();
        if views
            .iter()
            .all(|v| v.all_meshes().all(|m| m.visibility_key == 0))
        {
            return;
        }
        let layers = Self::shadow_layers(&self.shadow_plan);
        let mut seen = std::mem::take(&mut self.seen);
        for view in views {
            let frustum = cull::Frustum::from_view_proj(view.camera.view_proj);
            let fog_reach = view
                .fog
                .filter(|f| f.cull)
                .and_then(|f| f.cull_distance())
                .map(|d| cull::FogReach::new(&view.camera, d));
            for m in view.all_meshes().filter(|m| m.visibility_key != 0) {
                let Some((lo, hi)) = self.world_box(view, m) else {
                    continue;
                };
                let in_view = frustum.aabb(lo, hi) && !fog_reach.is_some_and(|r| r.hides((lo, hi)));
                // A caster counts when it is in a shadow map and its shadow can fall in view.
                let casts = m.cast_shadows && !m.blended();
                let in_shadow = casts
                    && layers.iter().any(|(f, light)| {
                        in_mask(light.culling_mask, m.layer)
                            && f.aabb_past_near(lo, hi)
                            && self.shadow_reaches(light, (lo, hi), &frustum, &view.camera)
                    });
                if in_view || in_shadow {
                    seen.push(m.visibility_key);
                }
            }
        }
        seen.sort_unstable();
        seen.dedup();
        self.seen = seen;
    }

    /// Each shadow layer's volume, with the light it is of.
    fn shadow_layers(plan: &shadows::ShadowPlan) -> Vec<(cull::Frustum, &Light)> {
        let mut layers = Vec::new();
        for slot in &plan.slots {
            let count = if slot.first == 0 {
                plan.cascades
            } else {
                plan.slots
                    .iter()
                    .map(|s| s.first)
                    .filter(|f| *f > slot.first)
                    .min()
                    .unwrap_or(shadows::MAX_CASCADES + plan.local_layers)
                    - slot.first
            };
            for m in plan
                .matrices
                .iter()
                .skip(slot.first as usize)
                .take(count as usize)
            {
                layers.push((cull::Frustum::from_view_proj(*m), &slot.light));
            }
        }
        layers
    }

    /// A mesh's box in the world: its bounds moved by its model, or a skinned mesh's bind-pose
    /// bounds under every bone (kept for the frame). `None` for a mesh not uploaded yet.
    fn world_box(&self, view: &WorldView, m: &MeshInstance) -> Option<(Vec3, Vec3)> {
        let (lo, hi) = self.meshes.get(&m.mesh)?.bounds;
        let Some((start, n)) = m.bones else {
            return Some(cull::transform_aabb(lo, hi, m.model));
        };
        let key = (view.bones.as_ptr() as usize, start, m.mesh);
        if let Some(b) = self.skin_boxes.borrow().get(&key) {
            return *b;
        }
        let bones = view
            .bones
            .get(start as usize..(start + n) as usize)
            .unwrap_or(&[]);
        let b = cull::skinned_aabb(lo, hi, bones);
        self.skin_boxes.borrow_mut().insert(key, b);
        b
    }

    /// Whether a caster's shadow from `light` can reach the view: for the sun, the box swept
    /// along the light past the shadow distance meets the frustum; for a local light, the light
    /// reaches into the frustum and the box is within its range.
    fn shadow_reaches(
        &self,
        light: &Light,
        (lo, hi): (Vec3, Vec3),
        frustum: &cull::Frustum,
        camera: &WorldCamera,
    ) -> bool {
        match light.kind {
            LightKind::Directional => {
                let dir = light.direction.normalize_or_zero();
                let reach = self.shadow_distance + ((lo + hi) * 0.5).distance(camera.position);
                let step = dir * reach;
                frustum.aabb(lo.min(lo + step), hi.max(hi + step))
            }
            _ => {
                let nearest = light.position.clamp(lo, hi);
                frustum.sphere(light.position, light.range)
                    && nearest.distance(light.position) <= light.range
            }
        }
    }

    /// `fog` as the pipeline runs it: without its light shafts where they're not supported.
    fn pipeline_fog(&self, fog: Option<Fog>) -> Option<Fog> {
        let shafts = self.pipeline.volumetric_fog;
        fog.map(|f| Fog {
            volumetric: f.volumetric.filter(|_| shafts),
            ..f
        })
    }

    /// Camera `key`'s exposure as last read back from the GPU (a frame or two late; None
    /// before the post pass has run for it).
    pub fn exposure(&self, key: u32) -> Option<ExposureReading> {
        self.bloom_pass.as_ref().and_then(|b| b.exposure(key))
    }

    /// Makes camera `key`'s auto exposure jump straight to what it sees next frame,
    /// instead of easing there (after a cut or a scene load).
    pub fn reset_exposure(&mut self, key: u32) {
        if let Some(b) = self.bloom_pass.as_mut() {
            b.reset_exposure(key);
        }
    }

    pub fn has_mesh(&self, id: u32) -> bool {
        self.meshes.contains_key(&id)
    }

    /// Sets (or replaces) texture `id`, drawn with [`WorldTexture::Asset`]. Invalid
    /// data is refused.
    pub fn set_texture(&mut self, gpu: &Gpu, id: u32, data: &TextureData) -> bool {
        if !data.is_valid() {
            return false;
        }
        let max = gpu.device.limits().max_texture_dimension_2d;
        if data.width > max || data.height > max {
            tracing::warn!(
                "texture {id} is {}x{}, over the GPU's {max}",
                data.width,
                data.height
            );
            return false;
        }
        self.keep_texture(gpu, id, CookedTexture::from_data(data));
        true
    }

    /// Uploads a file's texture: whole, or (streaming) from the level it starts at, its chain kept.
    fn keep_texture(&mut self, gpu: &Gpu, id: u32, data: CookedTexture) {
        if self.texture_streaming {
            let source = std::sync::Arc::new(data);
            let reader = self.texture_sources.get(&id).cloned();
            let top = self.streaming.add(id, source.clone(), reader);
            // The levels let go of are gone from `source`'s copy, not this one.
            self.upload_texture(gpu, id, &source, top);
        } else {
            self.streaming.remove(id);
            self.upload_texture(gpu, id, &data, 0);
        }
    }

    /// Where texture `id` can be made again (its file; `None`: nowhere). Set before the texture:
    /// with streaming on, a source that reads levels alone keeps only the levels on the GPU in
    /// memory, and a texture loaded while streaming was off streams once it is switched on.
    pub fn set_texture_source(
        &mut self,
        id: u32,
        source: Option<std::sync::Arc<dyn streaming::TextureSource>>,
    ) {
        match source {
            Some(s) => self.texture_sources.insert(id, s),
            None => self.texture_sources.remove(&id),
        };
    }

    /// Streaming's reads and loads finish at once (screenshot and bench runs).
    pub fn set_streaming_blocking(&mut self, on: bool) {
        self.streaming.blocking = on;
    }

    /// Whether the GPU takes block-compressed (BC) textures.
    pub fn supports_bc(gpu: &Gpu) -> bool {
        gpu.device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
    }

    /// Sets texture `id` from a cooked texture (`platypus-app --cook`): its levels upload as they
    /// are. Refused when invalid, too big, or block-compressed on a GPU without BC.
    pub fn set_cooked_texture(&mut self, gpu: &Gpu, id: u32, data: &CookedTexture) -> bool {
        let max = gpu.device.limits().max_texture_dimension_2d;
        if !data.is_valid()
            || data.width > max
            || data.height > max
            || (data.format != TexelFormat::Rgba8 && !Self::supports_bc(gpu))
        {
            return false;
        }
        if self.texture_streaming {
            self.keep_texture(gpu, id, data.clone());
        } else {
            self.streaming.remove(id);
            self.upload_texture(gpu, id, data, 0);
        }
        true
    }

    /// Makes texture `id` on the GPU from `data`'s levels from `top` down (0: all of them); its
    /// size for scripts and samplers stays the full one.
    fn upload_texture(&mut self, gpu: &Gpu, id: u32, data: &CookedTexture, top: u32) {
        // sRGB textures can also be read as data (a photo used as a bump map), and data
        // textures are the same either way.
        let (format, linear_format) = match data.format {
            TexelFormat::Rgba8 => (
                if data.srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                wgpu::TextureFormat::Rgba8Unorm,
            ),
            TexelFormat::Bc1 => (
                if data.srgb {
                    wgpu::TextureFormat::Bc1RgbaUnormSrgb
                } else {
                    wgpu::TextureFormat::Bc1RgbaUnorm
                },
                wgpu::TextureFormat::Bc1RgbaUnorm,
            ),
            TexelFormat::Bc3 => (
                if data.srgb {
                    wgpu::TextureFormat::Bc3RgbaUnormSrgb
                } else {
                    wgpu::TextureFormat::Bc3RgbaUnorm
                },
                wgpu::TextureFormat::Bc3RgbaUnorm,
            ),
        };
        let top = (top as usize).min(data.mips.len().saturating_sub(1));
        let levels = &data.mips[top..];
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("world texture"),
            size: wgpu::Extent3d {
                width: (data.width >> top).max(1),
                height: (data.height >> top).max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[linear_format],
        });
        for (level, px) in levels.iter().enumerate() {
            // Block-compressed levels copy whole blocks: their physical size.
            let size = texture
                .size()
                .mip_level_size(level as u32, wgpu::TextureDimension::D2)
                .physical_size(format);
            let (bw, _) = format.block_dimensions();
            let row = size.width / bw * data.format.block_bytes();
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                px,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
                size,
            );
        }
        let srgb = texture.create_view(&Default::default());
        let linear = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(linear_format),
            ..Default::default()
        });
        self.textures.insert(
            id,
            AssetTexture {
                srgb,
                linear,
                target: None,
                filter: data.filter,
                wrap: data.wrap,
                anisotropy: data.anisotropy,
                size: (data.width, data.height),
            },
        );
        self.material_groups.clear();
    }

    /// Render texture `id`'s colour (sRGB) view, for the UI renderer to show it
    /// (`UiRenderer::set_external_image`); `None` for another kind of texture.
    pub fn render_texture_view(&self, id: u32) -> Option<&wgpu::TextureView> {
        let t = self.textures.get(&id)?;
        t.target.as_ref().map(|_| &t.srgb)
    }

    /// Makes (or resizes) render texture `id`: cameras draw into it
    /// ([`WorldView::target_texture`]) and materials and sprites show it like any kept
    /// texture ([`WorldTexture::Asset`]).
    pub fn set_render_texture(&mut self, gpu: &Gpu, id: u32, size: (u32, u32)) {
        let max = gpu.device.limits().max_texture_dimension_2d;
        let size = (size.0.clamp(1, max), size.1.clamp(1, max));
        if self
            .textures
            .get(&id)
            .is_some_and(|t| t.target.is_some() && t.size == size)
        {
            return;
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render texture"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: RENDER_TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let srgb = texture.create_view(&Default::default());
        let linear = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        self.textures.insert(
            id,
            AssetTexture {
                target: Some(srgb.clone()),
                srgb,
                linear,
                filter: TextureFilter::Bilinear,
                wrap: TextureWrap::Clamp,
                anisotropy: 1,
                size,
            },
        );
        self.streaming.remove(id);
        self.material_groups.clear();
    }

    pub fn remove_texture(&mut self, id: u32) {
        if id == MISSING_TEXTURE || id == DEFAULT_PARTICLE_TEXTURE {
            return;
        }
        self.textures.remove(&id);
        self.streaming.remove(id);
        self.texture_sources.remove(&id);
        self.material_groups.clear();
    }

    /// Texture streaming's work for a frame: each draw of a streamed texture asks for the level
    /// its size on screen needs (`target_height` physical pixels tall), then the levels kept
    /// change within the budget. Switched off, streamed textures go back whole (keeping their
    /// chains, so switching on again streams them).
    fn stream_textures(&mut self, gpu: &Gpu, views: &[WorldView], target_height: u32) {
        if !self.texture_streaming {
            for id in self.streaming.whole() {
                if let Some(source) = self.streaming.source(id) {
                    self.upload_texture(gpu, id, &source, 0);
                }
            }
            return;
        }
        // Textures loaded while it was off: their chains are made again, then they stream.
        let late: Vec<(u32, std::sync::Arc<dyn streaming::TextureSource>)> = self
            .texture_sources
            .iter()
            .filter(|(id, _)| self.textures.contains_key(id) && !self.streaming.contains(**id))
            .map(|(id, s)| (*id, s.clone()))
            .collect();
        for (id, source) in late {
            self.streaming.load_again(id, source);
        }
        for (id, chain) in self.streaming.loaded_again() {
            if self.textures.contains_key(&id) {
                self.keep_texture(gpu, id, chain);
            }
        }
        self.streaming.tick();
        if self.streaming.due() {
            self.work_out_levels(views, target_height);
        }
        // Every frame: changes left over by the per-frame upload limit go up as soon as they can.
        self.apply_streaming_plan(gpu);
        let s = self.streaming.stats();
        self.stats.streamed_textures = s.textures;
        self.stats.streamed_bytes = s.resident;
        self.stats.streamed_wanted = s.wanted;
    }

    /// Each draw of a streamed texture asks for its level, then the kept levels change.
    fn work_out_levels(&mut self, views: &[WorldView], target_height: u32) {
        self.streaming.begin_frame();
        for view in views {
            let height = view.viewport[3] * target_height as f32;
            let camera = &view.camera;
            let side = camera
                .forward
                .cross(Vec3::Y)
                .try_normalize()
                .unwrap_or(Vec3::X);
            for m in view.all_meshes() {
                if !streaming::mesh_textures(m).any(|id| self.streaming.contains(id)) {
                    continue;
                }
                let Some((lo, hi)) = self.world_box(view, m) else {
                    continue;
                };
                let pixels = streaming::screen_size(camera, lo, hi, side, height);
                // How many times the texture repeats across the box: from the mesh's UV
                // density at the object's scale when it has one, else once (times its tiling).
                let density = self.meshes.get(&m.mesh).map_or(0.0, |b| b.uv_density);
                let across = if density > 0.0 {
                    let scale = (m.model.x_axis.truncate().length()
                        + m.model.y_axis.truncate().length()
                        + m.model.z_axis.truncate().length())
                        / 3.0;
                    density / scale.max(1e-6) * (hi - lo).length()
                } else {
                    1.0
                };
                let tiling = m.tiling[0].abs().max(m.tiling[1].abs()) * across;
                for id in streaming::mesh_textures(m) {
                    if let Some(size) = self.streaming.size(id) {
                        let level =
                            streaming::wanted_level(size, tiling, pixels, self.streaming_bias);
                        self.streaming.want(id, level);
                    }
                }
            }
        }
    }

    /// Uploads the levels the streaming plan changes this frame.
    fn apply_streaming_plan(&mut self, gpu: &Gpu) {
        for (id, top) in self.streaming.plan(self.streaming_budget) {
            if let Some(source) = self.streaming.source(id) {
                self.upload_texture(gpu, id, &source, top);
            }
        }
    }

    /// A kept texture's size in pixels.
    pub fn texture_size(&self, id: u32) -> Option<(u32, u32)> {
        self.textures.get(&id).map(|t| t.size)
    }

    /// How many decals the last render drew (those whose image had loaded).
    pub fn decal_count(&self) -> usize {
        self.decals.count
    }

    /// Sets (or clears) the sky: the environment reflections and sky light come from, and
    /// what views with `skybox` show behind everything. Redrawn on the next render.
    pub fn set_sky(&mut self, sky: Option<Sky>) {
        if self.sky != sky {
            self.sky = sky;
            self.sky_dirty = true;
        }
    }

    /// Lights surfaces with baked light probes in place of the ambient colour or the sky's
    /// light (`None`: back to those). Returns false, changing nothing, for a grid too wide
    /// for a texture ([`baked::fits`]). The same `id` is not uploaded twice.
    pub fn set_baked(&mut self, gpu: &Gpu, baked: Option<&baked::BakedLighting>) -> bool {
        match baked {
            None => self.baked = None,
            Some(b) if !baked::fits(&b.data) => return false,
            Some(b) if self.baked.as_ref().is_some_and(|g| g.id == b.id) => {}
            Some(b) => self.baked = Some(baked::upload(gpu, b.id, &b.data, false)),
        }
        true
    }

    pub fn sky(&self) -> Option<&Sky> {
        self.sky.as_ref()
    }

    /// Draws the sky into a fresh environment map (or drops it with no sky).
    fn redraw_sky(&mut self, gpu: &Gpu) {
        let Some(sky) = self.sky else {
            self.env_map = environment::EnvMap::new(gpu, 1);
            return;
        };
        let pass = self
            .env_pass
            .get_or_insert_with(|| environment::EnvPass::new(gpu));
        let map = environment::EnvMap::new(gpu, 128);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        pass.draw_sky(gpu, &mut encoder, &map, &sky);
        gpu.queue.submit([encoder.finish()]);
        self.env_map = map;
    }

    /// Plans and draws this frame's shadow maps from `view` (the main screen view):
    /// every view drawn this frame reads them.
    fn draw_shadows(
        &mut self,
        gpu: &Gpu,
        view: Option<&WorldView>,
        textures: &[&wgpu::TextureView],
    ) {
        let plan = match view {
            Some(v) if self.shadow_quality != ShadowQuality::Disable => shadows::plan(
                &v.camera,
                &v.lights,
                shadows::PlanSettings {
                    distance: self.shadow_distance,
                    resolution: self.shadow_resolution,
                    local_resolution: (self.shadow_resolution / 2).max(256),
                    cascades: self.shadow_cascades,
                    local_lights: self.pipeline.additional_light_shadows,
                },
            ),
            _ => shadows::ShadowPlan {
                matrices: vec![Mat4::IDENTITY; shadows::MAX_CASCADES as usize],
                ..Default::default()
            },
        };
        let max = gpu.device.limits().max_texture_dimension_2d;
        let res = self.shadow_resolution.clamp(16, max);
        let local_res = (res / 2).max(16);
        if self.sun_shadows.res != res || self.sun_shadows.layers.len() < plan.cascades as usize {
            let layers = plan
                .cascades
                .max(self.sun_shadows.layers.len() as u32)
                .max(1);
            self.sun_shadows = ShadowArray::new(gpu, "sun shadows", res, layers);
        }
        if self.local_shadows.res != local_res
            || self.local_shadows.layers.len() < plan.local_layers as usize
        {
            let layers = plan
                .local_layers
                .max(self.local_shadows.layers.len() as u32)
                .max(1);
            self.local_shadows = ShadowArray::new(gpu, "light shadows", local_res, layers);
        }
        let matrices: Vec<[[f32; 4]; 4]> =
            plan.matrices.iter().map(|m| m.to_cols_array_2d()).collect();
        Self::upload(gpu, &mut self.shadow_matrices, "shadow matrices", &matrices);
        let Some(view) = view.filter(|_| !plan.slots.is_empty()) else {
            self.shadow_plan = plan;
            return;
        };
        // The casters, once per culling mask among the casting lights.
        let mut masks: Vec<u32> = Vec::new();
        for slot in &plan.slots {
            if !masks.contains(&slot.light.culling_mask) {
                masks.push(slot.light.culling_mask);
            }
        }
        struct ShadowRun {
            mesh: u32,
            lod: u8,
            material: MaterialKey,
            cutout: bool,
            skinned: bool,
            /// Skinned on the GPU this frame: its first skinned vertex.
            vertices: Option<u32>,
            range: Range<u32>,
        }
        frame_times::mark("shadows: before");
        let mut instances: Vec<GpuMesh> = Vec::new();
        // A caster outside every layer of its lights (what lies before a layer's near plane
        // still casts into it) leaves the maps as they are.
        let layers = Self::shadow_layers(&plan);
        // Skinned cut-outs cast solid shadows.
        // A custom shader's casters bind their material too (its `vertex` and `surface` may read
        // its values), so they go the cut-out way, skinned ones included.
        let cutout = |m: &MeshInstance| {
            (m.mode == RenderMode::Cutout && m.bones.is_none())
                || self.shader_of(&m.material_key()) != 0
        };
        // Per culling mask: the casters sorted by mesh (and cut-out material), each with its box
        // (the renderer's copy for a shared mesh). The key is worked out once per caster, and
        // ties keep the list's order, as a stable sort did.
        // Casters draw the level of detail the camera sees (as Unity's shadows do).
        type ShadowKey = (u32, u8, bool, bool, Option<MaterialKey>);
        type Caster<'a> = (ShadowKey, usize, &'a MeshInstance, Option<(Vec3, Vec3)>);
        let pick = self.lod_pick(&view.camera);
        let own = view.meshes.len();
        let cache = self
            .shared_cache
            .serves(&view.shared)
            .then_some(&self.shared_cache);
        // Shared casters in batches are culled per layer on the GPU (below); the CPU takes the rest.
        let gpu_shadows =
            self.gpu_cull.is_some() && cache.is_some() && !self.shared_cache.batches.is_empty();
        let mut casters_by_mask: Vec<(u32, Vec<Caster>)> = Vec::new();
        for &mask in &masks {
            let mut casters: Vec<Caster> = view
                .all_meshes()
                .enumerate()
                .filter(|(i, _)| !(gpu_shadows && *i >= own))
                .filter(|(_, m)| self.meshes.contains_key(&m.mesh))
                .filter(|(_, m)| m.cast_shadows && !m.blended() && in_mask(mask, m.layer))
                .map(|(i, m)| {
                    let bounds = match cache.filter(|_| i >= own) {
                        Some(c) => c.boxes[view.shared.shown[i - own] as usize],
                        None => self.world_box(view, m),
                    };
                    let lod = match (bounds, self.meshes.get(&m.mesh)) {
                        (Some(b), Some(mesh)) => {
                            let flags = mesh_lod::flag_bits(m.lod_bias, m.lod_level);
                            pick.pick(&mesh.levels, b, flags, false).0
                        }
                        _ => 0,
                    };
                    let key = (
                        m.mesh,
                        lod,
                        m.bones.is_some(),
                        cutout(m),
                        cutout(m).then(|| m.material_key()),
                    );
                    (key, i, m, bounds)
                })
                .filter(|(.., b)| {
                    b.is_none_or(|(lo, hi)| {
                        layers.iter().any(|(f, light)| {
                            light.culling_mask == mask && f.aabb_past_near(lo, hi)
                        })
                    })
                })
                .collect();
            casters.sort_unstable_by_key(|c| (c.0, c.1));
            casters_by_mask.push((mask, casters));
        }
        // Each layer (a cascade of the sun, a face of a point light) draws only the casters that reach
        // its own volume: a tree outside a cascade's box is not drawn into that cascade.
        let mut runs_by_layer: Vec<(u32, Vec<ShadowRun>)> = Vec::new();
        for slot in &plan.slots {
            let casters = &casters_by_mask
                .iter()
                .find(|(mask, _)| *mask == slot.light.culling_mask)
                .expect("made above")
                .1;
            let count = if slot.first < shadows::MAX_CASCADES {
                plan.cascades
            } else if slot.light.kind == LightKind::Point {
                6
            } else {
                1
            };
            for matrix in slot.first..slot.first + count {
                let frustum = cull::Frustum::from_view_proj(plan.matrices[matrix as usize]);
                let mut runs: Vec<ShadowRun> = Vec::new();
                for &((_, lod, ..), _, m, bounds) in casters {
                    if bounds.is_some_and(|(lo, hi)| !frustum.aabb_past_near(lo, hi)) {
                        continue;
                    }
                    let i = instances.len() as u32;
                    // Skinned on the GPU this frame: drawn as a rigid mesh where its vertices are.
                    let vertices = self.skinned_vertices(&view.bones, m);
                    let model = if vertices.is_some() {
                        Mat4::IDENTITY
                    } else {
                        m.model
                    };
                    instances.push(GpuMesh {
                        model: model.to_cols_array_2d(),
                        // Normals only for the casters whose vertex or surface may read them.
                        normal: if cutout(m) {
                            model.inverse().transpose().to_cols_array_2d()
                        } else {
                            Zeroable::zeroed()
                        },
                        color: m.color,
                        tiling: m.tiling,
                        // Cut-out casters (mode 1) have holes where their surface's alpha is low.
                        layer: [0, 0, u32::from(m.mode == RenderMode::Cutout), 0],
                        // A baked animation moves the caster as it moves the mesh.
                        vat: m.vat_lanes(),
                        maps: [
                            0.0,
                            0.0,
                            m.alpha_cutoff,
                            match (m.bones, vertices) {
                                (Some(run), None) => {
                                    (self.bone_pack.borrow_mut().place(&view.bones, run) + 1) as f32
                                }
                                _ => 0.0,
                            },
                        ],
                        ..Zeroable::zeroed()
                    });
                    let skinned = m.bones.is_some() && vertices.is_none();
                    let key = if cutout(m) {
                        m.material_key()
                    } else {
                        MaterialKey::default()
                    };
                    match runs.last_mut() {
                        Some(r)
                            if r.mesh == m.mesh
                                && r.lod == lod
                                && r.cutout == cutout(m)
                                && r.skinned == skinned
                                && r.vertices.is_none()
                                && vertices.is_none()
                                && r.material == key
                                && r.range.end == i =>
                        {
                            r.range.end += 1
                        }
                        _ => runs.push(ShadowRun {
                            mesh: m.mesh,
                            lod,
                            material: key,
                            cutout: cutout(m),
                            skinned,
                            vertices,
                            range: i..i + 1,
                        }),
                    }
                }
                runs_by_layer.push((matrix, runs));
            }
        }
        frame_times::mark("shadows: cull");
        self.stats.shadow_casters = instances.len();
        Self::upload(gpu, &mut self.shadow_casters, "shadow casters", &instances);
        self.grow_identity(gpu, instances.len());
        self.bone_pack.get_mut().upload(gpu, &mut self.bones);
        // Cut-out casters need their textures.
        let mut groups: HashMap<MaterialKey, wgpu::BindGroup> = HashMap::new();
        let cutout_batches: Vec<MaterialKey> = if gpu_shadows {
            self.shared_cache
                .batches
                .iter()
                .filter(|b| b.key.3 || self.shader_of(&b.key.1) != 0)
                .map(|b| b.key.1)
                .collect()
        } else {
            Vec::new()
        };
        for key in runs_by_layer
            .iter()
            .flat_map(|(_, runs)| runs.iter().map(|r| r.material))
            .chain(std::iter::once(MaterialKey::default()))
            .chain(cutout_batches)
        {
            if let std::collections::hash_map::Entry::Vacant(e) = groups.entry(key) {
                e.insert(self.material_group(gpu, key, textures, &[]));
            }
        }
        // One globals slot per layer, its matrix as the view.
        let layer_count = shadows::MAX_CASCADES as usize + plan.local_layers as usize;
        if self.shadow_globals.size() < self.stride * layer_count as u64 {
            self.shadow_globals = Self::buffer(
                gpu,
                "shadow globals",
                self.stride * layer_count.next_power_of_two() as u64,
                wgpu::BufferUsages::UNIFORM,
            );
        }
        for (layer, m) in plan.matrices.iter().enumerate() {
            // Shaders' vertex hooks move casters as they move what they cast for.
            let globals = GpuGlobals {
                view_proj: m.to_cols_array_2d(),
                time: [self.time, 0.0, 0.0, 0.0],
                ..Zeroable::zeroed()
            };
            gpu.queue.write_buffer(
                &self.shadow_globals,
                self.stride * layer as u64,
                bytemuck::bytes_of(&globals),
            );
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow casters"),
            layout: &self.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.shadow_globals,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<GpuGlobals>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.quads.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.shadow_casters.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.shadow_casters.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.bones.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.dummy_storage.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.identity_index.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.vat_atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: self.decals.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&self.decals.view),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(&self.white),
                },
            ],
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        // The casters skinned on the GPU, before the maps draw them.
        self.encode_skinning(gpu, &mut encoder);
        // The shared casters: each layer culls the main view's shown ones on the GPU into its
        // part of `shadow_index` and draws them one indirect draw a batch, from the shared
        // records (`gpu_cull.rs`).
        let slot_matrices = |slot: &shadows::ShadowSlot| -> Vec<u32> {
            if slot.first < shadows::MAX_CASCADES {
                (0..plan.cascades).collect()
            } else {
                let count = if slot.light.kind == LightKind::Point {
                    6
                } else {
                    1
                };
                (slot.first..slot.first + count).collect()
            }
        };
        let layer_jobs: Vec<(u32, u32)> = if gpu_shadows {
            plan.slots
                .iter()
                .flat_map(|s| {
                    slot_matrices(s)
                        .into_iter()
                        .map(move |m| (m, s.light.culling_mask))
                })
                .collect()
        } else {
            Vec::new()
        };
        let jobs: Vec<gpu_cull::CullJob> = layer_jobs
            .iter()
            .map(|&(m, mask)| {
                gpu_cull::CullJob::shadow(view, plan.matrices[m as usize], mask, pick)
            })
            .collect();
        let layout = self.slot_layout();
        let need = jobs.len() * layout.room as usize;
        if (self.shadow_index.size() as usize) < need * 4 {
            self.shadow_index = Self::storage::<u32>(gpu, "shadow index", need.next_power_of_two());
        }
        let job_slots = match (&mut self.gpu_cull, &self.hiz) {
            (Some(c), Some(h)) if !jobs.is_empty() => c.encode(
                gpu,
                &mut encoder,
                gpu_cull::CullFrame {
                    jobs: &jobs,
                    cache: &self.shared_cache,
                    layout: &layout,
                    out: &self.shadow_index,
                    out_base: 0,
                    hiz: h.view(),
                },
            ),
            _ => None,
        };
        let shared_group = job_slots.as_ref().map(|_| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shared shadow casters"),
                layout: &self.globals_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.shadow_globals,
                            offset: 0,
                            size: wgpu::BufferSize::new(std::mem::size_of::<GpuGlobals>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.quads.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.mesh_instances.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.shadow_casters.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.bones.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.dummy_storage.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: self.shadow_index.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&self.vat_atlas.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: self.decals.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 9,
                        resource: wgpu::BindingResource::TextureView(&self.decals.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 10,
                        resource: wgpu::BindingResource::TextureView(&self.white),
                    },
                ],
            })
        });
        for slot in &plan.slots {
            let layers: Vec<(u32, &wgpu::TextureView)> = if slot.first < shadows::MAX_CASCADES {
                (0..plan.cascades)
                    .map(|c| (c, &self.sun_shadows.layers[c as usize]))
                    .collect()
            } else {
                let first = slot.first - shadows::MAX_CASCADES;
                let count = if slot.light.kind == LightKind::Point {
                    6
                } else {
                    1
                };
                (first..first + count)
                    .map(|l| {
                        (
                            shadows::MAX_CASCADES + l,
                            &self.local_shadows.layers[l as usize],
                        )
                    })
                    .collect()
            };
            for (matrix, target) in layers {
                self.stats.shadow_maps += 1;
                let runs = &runs_by_layer
                    .iter()
                    .find(|(m, _)| *m == matrix)
                    .expect("made above")
                    .1;
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("world shadow map"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: target,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_bind_group(0, &group, &[(self.stride * u64::from(matrix)) as u32]);
                for run in runs {
                    // Compute-skinned casters draw from the frame's streams (`M11-SKN-02`).
                    let streams = run
                        .vertices
                        .and_then(|first| Some(self.skinning.as_ref()?.streams(first)));
                    if run.cutout {
                        let p = self.shadows_of(self.shader_of(&run.material));
                        pass.set_pipeline(match (run.skinned, streams.is_some()) {
                            (true, _) => &p.skinned,
                            (false, true) => &p.cutout_compact,
                            (false, false) => &p.cutout,
                        });
                        pass.set_bind_group(1, &groups[&run.material], &[]);
                    } else if run.skinned {
                        pass.set_pipeline(&self.shadows.skinned);
                    } else if streams.is_some() {
                        pass.set_pipeline(&self.shadows.plain_compact);
                    } else {
                        pass.set_pipeline(&self.shadows.plain);
                    }
                    if let Some(mesh) = self.meshes.get(&run.mesh) {
                        match streams {
                            Some((positions, shading)) => {
                                pass.set_vertex_buffer(0, positions);
                                if run.cutout {
                                    pass.set_vertex_buffer(1, shading);
                                }
                            }
                            None => pass.set_vertex_buffer(0, mesh.vertices.slice(..)),
                        }
                        if let (true, Some(skin)) = (run.skinned, &mesh.skin) {
                            pass.set_vertex_buffer(1, skin.slice(..));
                        }
                        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(mesh.range(run.lod), 0, run.range.clone());
                    }
                }
                // The layer's GPU-culled shared casters. (Recording these into render bundles and
                // replaying them was tried and measured no faster, 2026-12-07.)
                let job = layer_jobs.iter().position(|&(m, _)| m == matrix);
                if let (Some(k), Some(slots), Some(shared_group), Some(c)) =
                    (job, &job_slots, &shared_group, &self.gpu_cull)
                {
                    pass.set_bind_group(
                        0,
                        shared_group,
                        &[(self.stride * u64::from(matrix)) as u32],
                    );
                    for (b, batch) in self.shared_cache.batches.iter().enumerate() {
                        let Some(mesh) = self.meshes.get(&batch.key.0) else {
                            continue;
                        };
                        let shader = self.shader_of(&batch.key.1);
                        if batch.key.3 || shader != 0 {
                            pass.set_pipeline(&self.shadows_of(shader).cutout);
                            pass.set_bind_group(1, &groups[&batch.key.1], &[]);
                        } else {
                            pass.set_pipeline(&self.shadows.plain);
                        }
                        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                        for l in 0..layout.levels(b) {
                            let at = u64::from(slots[k] + layout.slot(b, l)) * gpu_cull::ARGS_SIZE;
                            pass.draw_indexed_indirect(&c.indirect, at);
                        }
                    }
                }
            }
        }
        frame_times::mark("shadows: encode");
        gpu.queue.submit([encoder.finish()]);
        frame_times::mark("shadows: submit");
        self.shadow_plan = plan;
    }

    /// The most samples per pixel up to `wanted` that the GPU can render `format` (and
    /// depth) with.
    fn supported_samples(gpu: &Gpu, format: wgpu::TextureFormat, wanted: u32) -> u32 {
        // Without the adapter-specific feature, only WebGPU's guaranteed 1 and 4 work.
        let specific = gpu
            .device
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let color = gpu.adapter.get_texture_format_features(format).flags;
        let depth = gpu.adapter.get_texture_format_features(DEPTH_FORMAT).flags;
        [8, 4, 2]
            .into_iter()
            .filter(|&n| specific || n == 4)
            .find(|&n| {
                n <= wanted && color.sample_count_supported(n) && depth.sample_count_supported(n)
            })
            .unwrap_or(1)
    }

    /// The multisampled colour target for `size` and `format`.
    fn msaa_target(
        &mut self,
        gpu: &Gpu,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> wgpu::TextureView {
        if self.msaa_targets.len() > 4 && !self.msaa_targets.contains_key(&(size, format, samples))
        {
            self.msaa_targets.clear();
        }
        self.msaa_targets
            .entry((size, format, samples))
            .or_insert_with(|| {
                gpu.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("world msaa"),
                        size: wgpu::Extent3d {
                            width: size.0,
                            height: size.1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
            .clone()
    }

    /// The pipelines of `shader` (0: the standard one) for a target, made on first use.
    fn pipelines(
        &mut self,
        gpu: &Gpu,
        format: wgpu::TextureFormat,
        samples: u32,
        shader: u32,
    ) -> Pipelines {
        let layout = &self.layout;
        let module = self
            .shaders
            .get(&shader)
            .map_or(&self.module, |s| &s.module);
        let cache = self.pipeline_cache.as_ref();
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let skin_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &SKIN_ATTRIBUTES,
        };
        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GizmoLine>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &LINE_ATTRIBUTES,
        };
        let fill_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FillVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &FILL_ATTRIBUTES,
        };
        let stroke_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Stroke>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &STROKE_ATTRIBUTES,
        };
        let make = |label: &str,
                    entry: (&str, &str),
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                    cull: Option<wgpu::Face>,
                    depth: (wgpu::CompareFunction, bool),
                    blend: Option<wgpu::BlendState>| {
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some(entry.0),
                        compilation_options: Default::default(),
                        buffers,
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: cull,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(depth.1),
                        depth_compare: Some(depth.0),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(entry.1),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache,
                })
        };
        let less = wgpu::CompareFunction::Less;
        // Quads at the same depth (planes) draw in their sorted order: a later one isn't hidden
        // by the depth an earlier one's soft edge wrote. Flat quads (2D sprites) and glows write no
        // depth at all (the `quad_glow` pipeline): among themselves only their sorted order
        // decides, so a spinning sprite that tilts by a rounding error isn't cut in half by
        // another at the same depth.
        let less_equal = wgpu::CompareFunction::LessEqual;
        // The depth pre-pass: colour masked off.
        let depth_pipe = |buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                          cull: Option<wgpu::Face>| {
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("world depth pre-pass"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_mesh"),
                        compilation_options: Default::default(),
                        buffers,
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: cull,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(less),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some("fs_mesh_depth"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::empty(),
                        })],
                    }),
                    multiview_mask: None,
                    cache,
                })
        };
        // Compute-skinned meshes' two streams (`M11-SKN-02`), with compute skinning on.
        let compact_on = self.skinning.is_some();
        let compact = || {
            let streams = compact_layouts().map(Some);
            let faces = [Some(wgpu::Face::Back), None];
            CompactPipelines {
                opaque: faces.map(|cull| {
                    make(
                        "world compute-skinned meshes",
                        ("vs_mesh", "fs_mesh"),
                        &streams,
                        cull,
                        (less, true),
                        blend,
                    )
                }),
                blend: faces.map(|cull| {
                    make(
                        "world compute-skinned see-through meshes",
                        ("vs_mesh", "fs_mesh"),
                        &streams,
                        cull,
                        (less, false),
                        blend,
                    )
                }),
                depth: faces.map(|cull| depth_pipe(&streams, cull)),
                after: faces.map(|cull| {
                    make(
                        "world compute-skinned meshes after the pre-pass",
                        ("vs_mesh", "fs_mesh"),
                        &streams,
                        cull,
                        (less_equal, false),
                        blend,
                    )
                }),
                glow: make(
                    "world compute-skinned glowing meshes",
                    ("vs_mesh", "fs_mesh"),
                    &streams,
                    None,
                    (less, false),
                    blend,
                ),
            }
        };
        self.pipelines
            .entry((shader, format, samples))
            .or_insert_with(|| Pipelines {
                // Planes are seen from both sides.
                quad: make(
                    "world quads",
                    ("vs_quad", "fs_quad"),
                    &[],
                    None,
                    (less_equal, true),
                    blend,
                ),
                quad_glow: make(
                    "world glowing quads",
                    ("vs_quad", "fs_quad"),
                    &[],
                    None,
                    (less_equal, false),
                    blend,
                ),
                // The background replaces colour and resets depth in the viewport.
                fill: make(
                    "world background",
                    ("vs_fill", "fs_fill"),
                    &[],
                    None,
                    (wgpu::CompareFunction::Always, true),
                    None,
                ),
                grid: make(
                    "world grid",
                    ("vs_fill", "fs_grid"),
                    &[],
                    None,
                    (less, false),
                    blend,
                ),
                lines: make(
                    "world gizmo lines",
                    ("vs_line", "fs_line"),
                    &[Some(line_layout.clone())],
                    None,
                    (less_equal, false),
                    blend,
                ),
                lines_hidden: make(
                    "world hidden gizmo lines",
                    ("vs_line", "fs_line_hidden"),
                    &[Some(line_layout.clone())],
                    None,
                    (wgpu::CompareFunction::Greater, false),
                    blend,
                ),
                fills: make(
                    "world fills",
                    ("vs_shape", "fs_shape"),
                    &[Some(fill_layout.clone())],
                    None,
                    (less_equal, false),
                    blend,
                ),
                strokes: make(
                    "world strokes",
                    ("vs_stroke", "fs_stroke"),
                    &[Some(stroke_layout.clone())],
                    None,
                    (less_equal, false),
                    blend,
                ),
                mesh: make(
                    "world meshes",
                    ("vs_mesh", "fs_mesh"),
                    &[Some(vertex_layout.clone())],
                    Some(wgpu::Face::Back),
                    (less, true),
                    blend,
                ),
                mesh_glow: make(
                    "world glowing meshes",
                    ("vs_mesh", "fs_mesh"),
                    &[Some(vertex_layout.clone())],
                    None,
                    (less, false),
                    blend,
                ),
                // See-through meshes don't hide what's drawn after them.
                mesh_blend: make(
                    "world see-through meshes",
                    ("vs_mesh", "fs_mesh"),
                    &[Some(vertex_layout.clone())],
                    Some(wgpu::Face::Back),
                    (less, false),
                    blend,
                ),
                mesh_double: make(
                    "world double-sided meshes",
                    ("vs_mesh", "fs_mesh"),
                    &[Some(vertex_layout.clone())],
                    None,
                    (less, true),
                    blend,
                ),
                mesh_blend_double: make(
                    "world double-sided see-through meshes",
                    ("vs_mesh", "fs_mesh"),
                    &[Some(vertex_layout.clone())],
                    None,
                    (less, false),
                    blend,
                ),
                mesh_depth: [Some(wgpu::Face::Back), None]
                    .map(|cull| depth_pipe(&[Some(vertex_layout.clone())], cull)),
                mesh_after: [Some(wgpu::Face::Back), None].map(|cull| {
                    make(
                        "world meshes after the depth pre-pass",
                        ("vs_mesh", "fs_mesh"),
                        &[Some(vertex_layout.clone())],
                        cull,
                        (less_equal, false),
                        blend,
                    )
                }),
                skinned: [
                    (Some(wgpu::Face::Back), true),
                    (None, true),
                    (Some(wgpu::Face::Back), false),
                    (None, false),
                ]
                .map(|(cull, writes)| {
                    make(
                        "world skinned meshes",
                        ("vs_mesh_skinned", "fs_mesh"),
                        &[Some(vertex_layout.clone()), Some(skin_layout.clone())],
                        cull,
                        (less, writes),
                        blend,
                    )
                }),
                compact: compact_on.then(compact),
            })
            .clone()
    }

    fn depth_view(&mut self, gpu: &Gpu, size: (u32, u32), samples: u32) -> wgpu::TextureView {
        if let Some(view) = self.depth.get(&(size, samples)) {
            return view.clone();
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("world depth"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            // Post-process passes that read depth bind it.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        // A few sizes at most: the screen, its mirrors, probe faces.
        if self.depth.len() > 8 {
            self.depth.clear();
        }
        self.depth.insert((size, samples), view.clone());
        view
    }

    /// Clears `target` to the camera's colour and draws `quads` into all of it.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &RenderTarget<'_>,
        camera: &WorldCamera,
        quads: &[WorldQuad],
        textures: &[&wgpu::TextureView],
    ) {
        let mut view = WorldView::new(*camera, [0.0, 0.0, 1.0, 1.0]);
        view.quads = quads.to_vec();
        self.render_views(gpu, target, &[view], textures);
    }

    /// Draws each camera's view into its viewport, in order. `target` is cleared to
    /// black first; parts no view covers stay black. `textures` are the textures
    /// quads and meshes refer to by index.
    pub fn render_views(
        &mut self,
        gpu: &Gpu,
        target: &RenderTarget<'_>,
        views: &[WorldView],
        textures: &[&wgpu::TextureView],
    ) {
        // Render textures, probes and mirrors draw from changed copies of views: those frames
        // copy the shared meshes into each view first.
        let flat: Vec<WorldView>;
        let views = if views.iter().any(|v| !v.shared.shown.is_empty())
            && views.iter().any(|v| {
                v.target_texture.is_some()
                    || !v.probes.is_empty()
                    || v.meshes.iter().any(|m| m.mirror.is_some())
            }) {
            flat = views.iter().map(WorldView::flattened).collect();
            &flat[..]
        } else {
            views
        };
        match views.iter().find(|v| !v.shared.shown.is_empty()) {
            Some(v) => {
                self.shared_cache.refresh(&v.shared, &self.meshes);
                // The shared records and the GPU's entry boxes go up before anything draws:
                // the shadow maps draw them too.
                let changed = self.shared_cache.take_dirty();
                self.upload_shared(gpu, &changed);
                if let Some(c) = &mut self.gpu_cull {
                    c.update_places(gpu, &mut self.shared_cache, &changed);
                }
            }
            None => self.shared_cache.forget(),
        }
        self.stats = WorldStats::default();
        self.decide_compute_skinning(gpu, views);
        self.stream_textures(gpu, views, target.size.1);
        self.post_time += self.grading.delta_time;
        self.post_frame = self.post_frame.wrapping_add(1);
        self.skin_boxes.get_mut().clear();
        self.bone_pack.get_mut().clear();
        if let Some(s) = &mut self.skinning {
            s.clear();
        }
        // Shadow maps once, from the biggest screen view, for every view this frame.
        let main = views
            .iter()
            .filter(|v| v.target_texture.is_none())
            .max_by(|a, b| {
                let area = |v: &WorldView| v.viewport[2] * v.viewport[3];
                area(a).total_cmp(&area(b))
            })
            .or_else(|| views.first());
        self.draw_shadows(gpu, main, textures);
        self.note_seen(views);
        // Cameras with a target texture first, each texture's in order, so the screen's
        // cameras see this frame's render.
        let mut targets: Vec<u32> = Vec::new();
        for v in views {
            if let Some(t) = v.target_texture
                && !targets.contains(&t)
            {
                targets.push(t);
            }
        }
        for id in targets {
            self.render_into_texture(gpu, id, views, textures);
        }
        let screen: Vec<WorldView>;
        let views = if views.iter().any(|v| v.target_texture.is_some()) {
            screen = views
                .iter()
                .filter(|v| v.target_texture.is_none())
                .cloned()
                .collect();
            &screen[..]
        } else {
            views
        };
        let scale = if self.render_scale.is_finite() {
            self.render_scale.clamp(0.25, 2.0)
        } else {
            1.0
        };
        let scaled = (
            ((target.size.0 as f32 * scale).round() as u32).max(1),
            ((target.size.1 as f32 * scale).round() as u32).max(1),
        );
        if scaled == target.size {
            self.render_views_unscaled(gpu, target, views, textures);
            return;
        }
        // Drawn at the scaled size, then stretched onto the target.
        let up = self
            .upscale
            .get_or_insert_with(|| upscale::Upscale::new(gpu));
        let texture = up.target(gpu, scaled, target.format);
        let rt = RenderTarget {
            view: &texture,
            format: target.format,
            size: scaled,
            scale: target.scale * scale,
        };
        self.render_views_unscaled(gpu, &rt, views, textures);
        if let Some(up) = self.upscale.as_mut() {
            up.blit(gpu, &texture, target.view, target.format);
        }
    }

    /// Draws the views targeting render texture `id` into it. The texture can't be read
    /// while it's drawn, so in its own cameras' views things showing it show plain colour
    /// (other render textures show their latest picture).
    fn render_into_texture(
        &mut self,
        gpu: &Gpu,
        id: u32,
        views: &[WorldView],
        textures: &[&wgpu::TextureView],
    ) {
        let Some((view, size)) = self
            .textures
            .get(&id)
            .and_then(|t| Some((t.target.clone()?, t.size)))
        else {
            return;
        };
        let own = |t: &mut Option<WorldTexture>| {
            if *t == Some(WorldTexture::Asset(id)) {
                *t = None;
            }
        };
        let mine: Vec<WorldView> = views
            .iter()
            .filter(|v| v.target_texture == Some(id))
            .map(|v| {
                let mut v = v.clone();
                v.target_texture = None;
                for m in &mut v.meshes {
                    own(&mut m.texture);
                    for t in [
                        &mut m.maps.normal,
                        &mut m.maps.metallic_gloss,
                        &mut m.maps.occlusion,
                        &mut m.maps.emission,
                        &mut m.maps.detail,
                    ] {
                        own(t);
                    }
                }
                for q in &mut v.quads {
                    own(&mut q.texture);
                }
                // The screen's views refresh probes.
                for p in &mut v.probes {
                    p.render = false;
                }
                v
            })
            .collect();
        let rt = RenderTarget {
            view: &view,
            format: RENDER_TEXTURE_FORMAT,
            size,
            scale: 1.0,
        };
        self.render_views_unscaled(gpu, &rt, &mine, textures);
    }

    fn render_views_unscaled(
        &mut self,
        gpu: &Gpu,
        target: &RenderTarget<'_>,
        views: &[WorldView],
        textures: &[&wgpu::TextureView],
    ) {
        self.update_probes(gpu, views, textures);
        if !views
            .iter()
            .any(|v| v.meshes.iter().any(|m| m.mirror.is_some()))
        {
            self.render_views_with(gpu, target, views, textures, &[], true);
            return;
        }
        // Mirrors: each mirror in the main view (the biggest) gets the scene rendered from
        // its reflected camera first; other views see the sky in them.
        let main = (0..views.len())
            .max_by(|&a, &b| {
                let area = |v: &WorldView| v.viewport[2] * v.viewport[3];
                area(&views[a]).total_cmp(&area(&views[b]))
            })
            .unwrap_or(0);
        let mut views = views.to_vec();
        let mut reflections = Vec::new();
        for i in 0..views[main].meshes.len() {
            let Some(mirror) = views[main].meshes[i].mirror else {
                continue;
            };
            let k = reflections.len();
            let view = reflection_view(&views[main], mirror);
            let texture = self.reflection_target(gpu, k, target.size);
            let rt = RenderTarget {
                view: &texture,
                format: bloom::HDR_FORMAT,
                size: target.size,
                scale: target.scale,
            };
            self.render_views_with(gpu, &rt, &[view], textures, &[], false);
            views[main].meshes[i].maps.reflection = Some(WorldTexture::Reflection(k));
            reflections.push(texture);
        }
        for (j, v) in views.iter_mut().enumerate() {
            if j != main {
                for m in &mut v.meshes {
                    m.mirror = None;
                }
            }
        }
        self.render_views_with(gpu, target, &views, textures, &reflections, true);
    }

    /// Renders the main view's reflection probes that need it: six 90° views from each
    /// probe into a 2D target, copied into its cubemap's faces, then blurred down.
    fn update_probes(&mut self, gpu: &Gpu, views: &[WorldView], textures: &[&wgpu::TextureView]) {
        let main = (0..views.len()).max_by(|&a, &b| {
            let area = |v: &WorldView| v.viewport[2] * v.viewport[3];
            area(&views[a]).total_cmp(&area(&views[b]))
        });
        let Some(main) = main else {
            return;
        };
        let main_view = &views[main];
        self.probe_maps
            .retain(|id, _| main_view.probes.iter().any(|p| p.id == *id));
        for probe in main_view.probes.clone() {
            let res = probe.resolution.clamp(16, 1024).next_power_of_two();
            let current = self
                .probe_maps
                .get(&probe.id)
                .is_some_and(|m| m.size == res);
            if current && !probe.render {
                continue;
            }
            let map = match self.probe_maps.remove(&probe.id) {
                Some(m) if m.size == res => m,
                _ => environment::EnvMap::new(gpu, res),
            };
            let face_target = self.probe_face_target(gpu, res);
            for face in 0..6u32 {
                let (forward, up) = environment::face_camera(face);
                let world = platypus_core::glam::camera::rh::view::look_at_mat4(
                    probe.position,
                    probe.position + forward,
                    up,
                )
                .inverse();
                let mut v = main_view.clone();
                v.grid = false;
                v.lines.clear();
                v.camera = WorldCamera::new(
                    world,
                    Projection::Perspective {
                        fov_y_degrees: 90.0,
                    },
                    0.05,
                    1000.0,
                    (res, res),
                    main_view.camera.clear,
                );
                v.viewport = [0.0, 0.0, 1.0, 1.0];
                v.clip_plane = None;
                // Probes don't see probes or mirrors (those reflect the sky here), nor
                // layers outside their mask.
                v.probes.clear();
                v.meshes.retain(|m| in_mask(probe.culling_mask, m.layer));
                v.quads.retain(|q| in_mask(probe.culling_mask, q.layer));
                for m in &mut v.meshes {
                    m.mirror = None;
                }
                let rt = RenderTarget {
                    view: &face_target,
                    format: bloom::HDR_FORMAT,
                    size: (res, res),
                    scale: 1.0,
                };
                self.render_views_with(gpu, &rt, &[v], textures, &[], false);
                let pass = self
                    .env_pass
                    .get_or_insert_with(|| environment::EnvPass::new(gpu));
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                pass.copy_face(gpu, &mut encoder, &face_target, &map, face);
                gpu.queue.submit([encoder.finish()]);
            }
            let pass = self
                .env_pass
                .get_or_insert_with(|| environment::EnvPass::new(gpu));
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            pass.blur_mips(gpu, &mut encoder, &map);
            gpu.queue.submit([encoder.finish()]);
            self.probe_maps.insert(probe.id, map);
        }
    }

    fn probe_face_target(&mut self, gpu: &Gpu, res: u32) -> wgpu::TextureView {
        self.probe_faces
            .entry(res)
            .or_insert_with(|| {
                gpu.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("probe face"),
                        size: wgpu::Extent3d {
                            width: res,
                            height: res,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: bloom::HDR_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
            .clone()
    }

    /// The bind group for a material's textures. Its sampler is the main texture's
    /// (with the quality's anisotropy and mip limit); maps share it.
    fn material_group(
        &mut self,
        gpu: &Gpu,
        key: MaterialKey,
        frame: &[&wgpu::TextureView],
        reflections: &[wgpu::TextureView],
    ) -> wgpu::BindGroup {
        let sampler_key = match key.base {
            Some(WorldTexture::Asset(id)) => {
                let t = self
                    .textures
                    .get(&id)
                    .unwrap_or(&self.textures[&MISSING_TEXTURE]);
                Some(SamplerKey {
                    filter: t.filter,
                    wrap: t.wrap,
                    anisotropy: self.anisotropic.level(t.anisotropy),
                    mip_limit: self.texture_mip_limit,
                })
            }
            _ => None,
        };
        let sampler = match sampler_key {
            Some(k) => self
                .samplers
                .entry(k)
                .or_insert_with(|| texture::sampler(&gpu.device, k))
                .clone(),
            None => self.sampler.clone(),
        };
        let view = |t: Option<WorldTexture>, linear: bool| -> &wgpu::TextureView {
            match t {
                None => &self.white,
                Some(WorldTexture::Frame(i)) => frame.get(i).copied().unwrap_or(&self.white),
                Some(WorldTexture::Asset(id)) => {
                    let a = self
                        .textures
                        .get(&id)
                        .unwrap_or(&self.textures[&MISSING_TEXTURE]);
                    if linear { &a.linear } else { &a.srgb }
                }
                Some(WorldTexture::Reflection(k)) => reflections.get(k).unwrap_or(&self.white),
            }
        };
        let views = [
            (0, view(key.base, false)),
            (2, view(key.normal, true)),
            (3, view(key.metallic_gloss, !key.metallic_srgb)),
            (4, view(key.occlusion, true)),
            (5, view(key.emission, false)),
            (6, view(key.detail, false)),
            (7, view(key.reflection, false)),
        ];
        let mut entries: Vec<wgpu::BindGroupEntry<'_>> = views
            .iter()
            .map(|&(binding, v)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(v),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&sampler),
        });
        let custom = self.custom_materials.get(&key.custom);
        let properties = custom.map_or(&self.no_properties, |c| &c.buffer);
        entries.push(wgpu::BindGroupEntry {
            binding: 8,
            resource: properties.as_entire_binding(),
        });
        // The custom shader's own textures (white where none is set), the scene behind in the slot
        // its shader names `scene` (this frame's grab, or an empty one).
        let scene_slot = self.scene_slot(key.custom);
        for (slot, binding) in shader::TEXTURE_BINDINGS.iter().enumerate() {
            let t = custom
                .and_then(|c| c.textures[slot])
                .map(WorldTexture::Asset);
            let v = if scene_slot == Some(slot) {
                self.scene_view.as_ref().unwrap_or(&self.scene_grab.empty)
            } else {
                view(t, false)
            };
            entries.push(wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(v),
            });
        }
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world material"),
            layout: &self.texture_layout,
            entries: &entries,
        })
    }

    /// The texture mirror `k` reflects into, made (or remade) at `size`.
    fn reflection_target(&mut self, gpu: &Gpu, k: usize, size: (u32, u32)) -> wgpu::TextureView {
        if self.reflection_targets.len() <= k {
            self.reflection_targets.resize(k + 1, None);
        }
        if let Some((view, s)) = &self.reflection_targets[k]
            && *s == size
        {
            return view.clone();
        }
        let view = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("mirror reflection"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: bloom::HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        self.reflection_targets[k] = Some((view.clone(), size));
        view
    }

    fn render_views_with(
        &mut self,
        gpu: &Gpu,
        target: &RenderTarget<'_>,
        views: &[WorldView],
        textures: &[&wgpu::TextureView],
        reflections: &[wgpu::TextureView],
        // The frame's last render (with MSAA), which post-processing applies to (not mirrors' and
        // probes', which are inputs to it).
        final_pass: bool,
    ) {
        let size = target.size;
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        // Each view's own decals (its camera's layers).
        let decals: Vec<&[Decal]> = views.iter().map(|v| &v.decals[..]).collect();
        // Light cookies share the decals' atlas.
        let cookies: Vec<u32> = views
            .iter()
            .flat_map(|v| v.lights.iter().filter_map(|l| l.cookie.map(|c| c.texture)))
            .collect();
        {
            let textures = &self.textures;
            self.decals.update(
                gpu,
                &decals,
                &cookies,
                &|id| textures.get(&id).map(|t| t.srgb.clone()),
                &|id| textures.get(&id).map(|t| t.linear.clone()),
            );
        }
        // With post-processing, the world goes into an HDR texture first.
        let bloom = self
            .bloom
            .filter(|b| b.intensity > 0.0)
            .filter(|_| final_pass && self.pipeline.hdr);
        let main = (0..views.len()).max_by(|&a, &b| {
            let area = |v: &WorldView| v.viewport[2] * v.viewport[3];
            area(&views[a]).total_cmp(&area(&views[b]))
        });
        let fxaa = final_pass && main.is_some_and(|m| views[m].fxaa);
        let features = self.pipeline;
        let mut grading = self.grading;
        // Without HDR, light clips at white: no bloom, exposure or tonemapping.
        if !features.hdr {
            grading = Grading {
                delta_time: grading.delta_time,
                ..Grading::default()
            };
        }
        // Auto exposure fading out keeps the pass going until it has.
        let fading = self.bloom_pass.as_ref().is_some_and(|b| b.fading());
        // Effects on the tonemapped picture, and effects on the HDR one before bloom.
        // (Ambient-only occlusion isn't a pass over the picture: the world pass does it.)
        let chain = final_pass
            && views
                .iter()
                .any(|v| v.post.iter().any(|e| e.on_screen() && !e.shader.hdr));
        let hdr_chain = final_pass
            && views
                .iter()
                .any(|v| v.post.iter().any(|e| e.on_screen() && e.shader.hdr));
        // Each view's ambient-only occlusion (`ambient.rs`): radius, intensity, bias, power.
        let ao_params: Vec<Option<[f32; 4]>> = views
            .iter()
            .map(|v| {
                final_pass
                    .then(|| v.post.iter().find_map(|e| e.ambient_only()))
                    .flatten()
            })
            .collect();
        let ao_on = ao_params.iter().any(Option::is_some);
        self.ao_view = ao_on.then(|| self.ambient.target(gpu, size));
        // Views with occlusion culling (screen views with GPU culling): their depth makes the next
        // frame's pyramid.
        let occluding =
            final_pass && self.gpu_cull.is_some() && views.iter().any(|v| v.occlusion_culling);
        // Whether any pass reads depth, which the world pass then keeps.
        let keep_depth = occluding
            || ao_on
            || (chain || hdr_chain)
                && views
                    .iter()
                    .any(|v| v.post.iter().any(|e| e.on_screen() && e.shader.depth));
        // See-through materials reading the scene behind them: the world pass stops after the
        // opaque things for a grab of it (`scene_grab.rs`), drawn from the HDR picture.
        let wants_scene = final_pass
            && views.iter().any(|v| {
                v.all_meshes()
                    .any(|m| m.blended() && self.scene_slot(m.material).is_some())
            });
        let keep_depth = keep_depth || wants_scene;
        let post = final_pass
            && (wants_scene
                || bloom.is_some()
                || fxaa
                || fading
                || chain
                || hdr_chain
                || !grading.is_identity());
        let hdr = post.then(|| {
            self.bloom_pass
                .get_or_insert_with(|| bloom::BloomPass::new(gpu))
                .hdr_view(gpu, size)
        });
        // FXAA reads the graded image, so that goes into a texture of its own.
        let fxaa_input = fxaa.then(|| {
            self.fxaa
                .get_or_insert_with(|| fxaa::Fxaa::new(gpu))
                .input(gpu, size, target.format)
        });
        // Post-process passes read the finished picture from a texture of their own.
        let chain_input = chain.then(|| {
            self.post_chain
                .get_or_insert_with(|| post::PostChain::new(gpu))
                .input(gpu, size, target.format)
        });
        let (color_view, color_format) = match &hdr {
            Some(view) => (view, bloom::HDR_FORMAT),
            None => (target.view, target.format),
        };
        // Mirrors and probes render without MSAA.
        let wanted = if final_pass { self.msaa } else { 1 };
        let samples = Self::supported_samples(gpu, color_format, wanted);
        frame_times::begin();
        let pipelines = self.pipelines(gpu, color_format, samples, 0);
        let depth = self.depth_view(gpu, size, samples);
        let msaa = (samples > 1).then(|| self.msaa_target(gpu, size, color_format, samples));
        if self.sky_dirty {
            self.sky_dirty = false;
            self.redraw_sky(gpu);
        }

        frame_times::mark("setup");
        // Everything for every view in shared buffers, with runs per view: opaque meshes
        // (grouped by mesh), then see-through meshes and quads back to front.
        let mut quads: Vec<GpuQuad> = Vec::new();
        // The frame's own records; the shared ones are already in the buffer (the renderer's
        // copies, first). `mesh_index` gives each drawn instance its record: a shared entry's
        // place, or `shared_len` plus its place among the frame's own.
        let shared_len = if views.iter().any(|v| self.shared_cache.serves(&v.shared)) {
            self.shared_cache.records.len()
        } else {
            0
        };
        let mut meshes: Vec<GpuMesh> = Vec::new();
        let mut mesh_index: Vec<u32> = Vec::new();
        let mut lights: Vec<GpuLight> = Vec::new();
        let mut per_view: Vec<ViewRuns> = Vec::new();
        // Views whose shared opaque meshes the GPU culls and draws, one indirect draw a batch
        // (`gpu_cull.rs`): the CPU passes them over.
        let gpu_culled: Vec<bool> = views
            .iter()
            .map(|v| {
                self.gpu_cull.is_some() && shared_len > 0 && self.shared_cache.serves(&v.shared)
            })
            .collect();
        for view in views {
            let gpu_view = gpu_culled[per_view.len()];
            let eye = view.camera.position;
            // How far along the view something is: straight-line distance in
            // perspective, distance along the view direction in orthographic (where
            // everything at one depth is equally far, like Unity's 2D sorting).
            let forward = view.camera.forward;
            let orthographic = view.camera.orthographic;
            let depth_of = |model: Mat4| {
                let at = model.w_axis.xyz();
                if orthographic {
                    (at - eye).dot(forward)
                } else {
                    at.distance_squared(eye)
                }
            };
            // The probe a mesh reflects: the smallest rendered one whose box holds its
            // centre.
            let probe_maps = &self.probe_maps;
            let probe_for = |m: &MeshInstance| -> Option<&ReflectionProbe> {
                let at = m.model.w_axis.xyz();
                view.probes
                    .iter()
                    .filter(|p| probe_maps.contains_key(&p.id))
                    .filter(|p| ((at - p.position).abs() - p.half_extents).max_element() <= 0.0)
                    .min_by(|a, b| {
                        let size = |p: &ReflectionProbe| {
                            p.half_extents.x * p.half_extents.y * p.half_extents.z
                        };
                        size(a).total_cmp(&size(b))
                    })
            };
            // A mesh's instance record, given its first bone slot. Safe on the worker pool.
            let record = |m: &MeshInstance, bones: f32| {
                let probe =
                    probe_for(m).map(|p| (p, probe_maps.get(&p.id).map_or(0, |map| map.mips)));
                gpu_mesh_record(m, probe, bones)
            };
            // The first bone in this frame's list, plus one (0: rigid). In turn: the pack is shared.
            let bone_slot = |m: &MeshInstance| {
                m.bones.map_or(0.0, |run| {
                    (self.bone_pack.borrow_mut().place(&view.bones, run) + 1) as f32
                })
            };
            let gpu_mesh = |m: &MeshInstance| record(m, bone_slot(m));
            let mesh_table = &self.meshes;
            let known = |m: &&MeshInstance| mesh_table.contains_key(&m.mesh);
            let frustum = cull::Frustum::from_view_proj(view.camera.view_proj);
            // Past the fog's cull distance nothing shows (measured as the fog is).
            let fog_reach = view
                .fog
                .filter(|f| f.cull)
                .and_then(|f| f.cull_distance())
                .map(|d| cull::FogReach::new(&view.camera, d));
            // What the fog hid, counted as it's culled (in view, past the fog).
            let fog_hid = std::cell::Cell::new(0usize);
            let fogged = |b: (Vec3, Vec3)| {
                let hid = fog_reach.is_some_and(|r| r.hides(b));
                fog_hid.set(fog_hid.get() + usize::from(hid));
                hid
            };
            // Skinned meshes by their bind-pose box under every bone (they move away from
            // their bounds with their bones).
            let sees = |m: &MeshInstance| {
                self.world_box(view, m)
                    .is_none_or(|(lo, hi)| frustum.aabb(lo, hi) && !fogged((lo, hi)))
            };
            // A rigid mesh's view test, safe on the worker pool (the fog count is atomic; skinned
            // meshes go through `sees`, whose boxes are cached in a RefCell).
            let fog_hid_rigid = std::sync::atomic::AtomicUsize::new(0);
            let sees_box = |(lo, hi): (Vec3, Vec3)| {
                if !frustum.aabb(lo, hi) {
                    return false;
                }
                let hid = fog_reach.is_some_and(|r| r.hides((lo, hi)));
                if hid {
                    fog_hid_rigid.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                !hid
            };
            let cutout = |m: &MeshInstance| m.mode == RenderMode::Cutout;
            // What groups opaque meshes into one instanced draw.
            let key_of = |m: &MeshInstance| -> OpaqueKey {
                (
                    m.mesh,
                    m.material_key(),
                    m.double_sided,
                    cutout(m),
                    m.bones.is_some(),
                    probe_for(m).map(|p| p.id),
                )
            };
            // Opaque meshes, grouped by mesh and texture (instancing). Rigid ones are tested and
            // keyed in one pass on the worker pool when there are many (straight into the list,
            // by their place in the view's list); sorting by (key, place) keeps the order a
            // stable sort gave, so the frame is the same either way.
            // The view's shared meshes come after its own; their boxes, keys and records are
            // the renderer's copies when it has them for this view's list.
            let own = view.meshes.len();
            let cache = self
                .shared_cache
                .serves(&view.shared)
                .then_some(&self.shared_cache);
            let place = |i: usize| view.shared.shown[i - own] as usize;
            // Each mesh's level of detail, by its world box.
            let pick = self.lod_pick(&view.camera);
            let lod_of = |mesh: u32, b: Option<(Vec3, Vec3)>| match (b, mesh_table.get(&mesh)) {
                (Some(b), Some(m)) => pick.level(&m.levels, b),
                _ => 0,
            };
            // (key, level, place in the view's list, cross-fade bits): a mesh near a generated
            // level's switch comes twice, its level fading out and the next fading in, as the GPU
            // cull does (`mesh_lod::LodPick::pick`, `M11-LOD-06`).
            type Opaque = (OpaqueKey, u8, u32, u32);
            let picked = |key: OpaqueKey, b: (Vec3, Vec3), mesh: u32, flags: u32, i: usize| {
                let (level, fade) = match mesh_table.get(&mesh) {
                    Some(m) => pick.pick(&m.levels, b, flags, true),
                    None => (0, None),
                };
                match fade {
                    Some((next, f)) => [
                        Some((key, level, i as u32, f)),
                        Some((key, next, i as u32, f | 256)),
                    ],
                    None => [Some((key, level, i as u32, 0)), None],
                }
            };
            let rigid = |(i, m): (usize, &MeshInstance)| -> [Option<Opaque>; 2] {
                if m.blended() || m.bones.is_some() || (gpu_view && i >= own) {
                    return [None, None];
                }
                if let Some(c) = cache.filter(|_| i >= own) {
                    let p = place(i);
                    return match c.boxes[p].filter(|b| sees_box(*b)) {
                        Some(b) => picked(c.keys[p], b, m.mesh, c.flags[p], i),
                        None => [None, None],
                    };
                }
                let Some(b) = mesh_table.get(&m.mesh) else {
                    return [None, None];
                };
                let bounds = cull::transform_aabb(b.bounds.0, b.bounds.1, m.model);
                if !sees_box(bounds) {
                    return [None, None];
                }
                let flags = mesh_lod::flag_bits(m.lod_bias, m.lod_level);
                picked(key_of(m), bounds, m.mesh, flags, i)
            };
            let mut opaque: Vec<Opaque> = if view.mesh_count() >= PARALLEL_INSTANCES {
                use platypus_jobs::rayon::prelude::*;
                (0..view.mesh_count())
                    .into_par_iter()
                    .flat_map_iter(|i| rigid((i, view.mesh_at(i))).into_iter().flatten())
                    .collect()
            } else {
                view.all_meshes()
                    .enumerate()
                    .flat_map(|x| rigid(x).into_iter().flatten())
                    .collect()
            };
            // Skinned meshes, and where the ones skinned on the GPU this frame have their vertices.
            let mut gpu_skinned: HashMap<u32, u32> = HashMap::new();
            for (i, m) in view
                .all_meshes()
                .enumerate()
                .filter(|(_, m)| m.bones.is_some() && !m.blended() && known(m) && sees(m))
            {
                let lod = lod_of(m.mesh, self.world_box(view, m));
                if let Some(v) = self.skinned_vertices(&view.bones, m) {
                    gpu_skinned.insert(i as u32, v);
                }
                opaque.push((key_of(m), lod, i as u32, 0));
            }
            // A mesh skinned on the GPU is drawn as a rigid one where its vertices already are.
            let skinned_record = |m: &MeshInstance| {
                let placed = MeshInstance {
                    model: Mat4::IDENTITY,
                    bones: None,
                    ..*m
                };
                let probe =
                    probe_for(m).map(|p| (p, probe_maps.get(&p.id).map_or(0, |map| map.mips)));
                gpu_mesh_record(&placed, probe, 0.0)
            };
            let record_at = |i: usize, bones: f32| {
                if gpu_skinned.contains_key(&(i as u32)) {
                    skinned_record(view.mesh_at(i))
                } else {
                    record(view.mesh_at(i), bones)
                }
            };
            fog_hid.set(fog_hid.get() + fog_hid_rigid.into_inner());
            frame_times::mark("pack: opaque cull");
            // Sorted as indices, comparing the keys in place (an entry is ~100 bytes: moving
            // those cost more than the sort saved).
            let by_key = |&a: &u32, &b: &u32| {
                let (x, y) = (&opaque[a as usize], &opaque[b as usize]);
                x.0.cmp(&y.0)
                    .then(x.1.cmp(&y.1))
                    .then(x.2.cmp(&y.2))
                    .then(x.3.cmp(&y.3))
            };
            let mut order: Vec<u32> = (0..opaque.len() as u32).collect();
            if order.len() >= PARALLEL_INSTANCES {
                use platypus_jobs::rayon::slice::ParallelSliceMut;
                order.par_sort_unstable_by(by_key);
            } else {
                order.sort_unstable_by(by_key);
            }
            frame_times::mark("pack: opaque sort");
            // Bone slots in draw order, then the records, written straight into the buffer (on
            // the pool when there are many).
            let slotted: Vec<(usize, f32, u32)> = order
                .iter()
                .map(|&o| {
                    let (_, _, i, fade) = opaque[o as usize];
                    (i as usize, bone_slot(view.mesh_at(i as usize)), fade)
                })
                .collect();
            // Shared entries are drawn from their kept records; the rest get records now.
            let is_shared = |i: usize| cache.is_some() && i >= own;
            let fresh: Vec<(usize, f32)> = slotted
                .iter()
                .filter(|&&(i, ..)| !is_shared(i))
                .map(|&(i, b, _)| (i, b))
                .collect();
            let mut next = (shared_len + meshes.len()) as u32;
            if fresh.len() >= PARALLEL_INSTANCES {
                use platypus_jobs::rayon::prelude::*;
                meshes.par_extend(fresh.par_iter().map(|&(i, b)| record_at(i, b)));
            } else {
                meshes.extend(fresh.iter().map(|&(i, b)| record_at(i, b)));
            }
            let first = mesh_index.len() as u32;
            mesh_index.extend(slotted.iter().map(|&(i, _, fade)| {
                let index = if is_shared(i) {
                    place(i) as u32
                } else {
                    next += 1;
                    next - 1
                };
                mesh_lod::faded_index(index, fade & 255, fade & 256 != 0)
            }));
            frame_times::mark("pack: opaque records");
            let mut opaque_runs: Vec<Run> = Vec::new();
            for (n, &o) in order.iter().enumerate() {
                let i = first + n as u32;
                let ((mesh, material, double_sided, cutout, skinned, probe), lod, at, _) =
                    opaque[o as usize];
                let vertices = gpu_skinned.get(&at).copied();
                let skinned = skinned && vertices.is_none();
                match opaque_runs.last_mut() {
                    Some(r)
                        if r.mesh == Some(mesh)
                            && r.lod == lod
                            && r.material == material
                            && r.double_sided == double_sided
                            && r.cutout == cutout
                            && r.skinned == skinned
                            && r.vertices.is_none()
                            && vertices.is_none()
                            && r.probe == probe
                            && r.range.end == i =>
                    {
                        r.range.end += 1
                    }
                    _ => opaque_runs.push(Run {
                        mesh: Some(mesh),
                        lod,
                        material,
                        double_sided,
                        cutout,
                        skinned,
                        vertices,
                        probe,
                        glow: false,
                        range: i..i + 1,
                    }),
                }
            }
            // See-through meshes and quads, back to front together.
            enum Item<'a> {
                Mesh(&'a MeshInstance),
                Quad(&'a WorldQuad),
            }
            let mut items: Vec<(i32, f32, Item)> = view
                .all_meshes()
                .filter(known)
                .filter(|m| m.blended())
                .filter(|m| sees(m))
                .map(|m| (0, depth_of(m.model), Item::Mesh(m)))
                .chain(
                    view.quads
                        .iter()
                        .filter(|q| {
                            let (lo, hi) = cull::QUAD_BOUNDS;
                            let b = cull::transform_aabb(lo, hi, q.model);
                            frustum.aabb(b.0, b.1) && !fogged(b)
                        })
                        .map(|q| (q.order, depth_of(q.model), Item::Quad(q))),
                )
                .collect();
            // Lower orders first, then far to near.
            items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
            let mut blended: Vec<(bool, Run)> = Vec::new();
            for (_, _, item) in items {
                match item {
                    Item::Mesh(m) => {
                        let i = mesh_index.len() as u32;
                        mesh_index.push((shared_len + meshes.len()) as u32);
                        let vertices = self.skinned_vertices(&view.bones, m);
                        meshes.push(match vertices {
                            Some(_) => skinned_record(m),
                            None => gpu_mesh(m),
                        });
                        blended.push((
                            true,
                            Run {
                                mesh: Some(m.mesh),
                                lod: lod_of(m.mesh, self.world_box(view, m)),
                                material: m.material_key(),
                                double_sided: m.double_sided,
                                cutout: false,
                                skinned: m.bones.is_some() && vertices.is_none(),
                                vertices,
                                probe: probe_for(m).map(|p| p.id),
                                glow: m.glow != MeshGlow::None,
                                range: i..i + 1,
                            },
                        ));
                    }
                    Item::Quad(q) => {
                        let i = quads.len() as u32;
                        let [r, g, b, a] = q.color;
                        // Premultiplied with no coverage: blending then just adds it.
                        let cover = if q.additive { 0.0 } else { a };
                        quads.push(GpuQuad {
                            model: q.model.to_cols_array_2d(),
                            color: [r * a, g * a, b * a, cover],
                            uv: q.uv,
                            params: [
                                f32::from(u8::from(matches!(
                                    q.texture,
                                    Some(WorldTexture::Asset(_))
                                ))),
                                0.0,
                                0.0,
                                0.0,
                            ],
                        });
                        match blended.last_mut() {
                            Some((false, run))
                                if run.material == MaterialKey::texture(q.texture)
                                    && run.glow == (q.additive || q.flat)
                                    && run.range.end == i =>
                            {
                                run.range.end += 1
                            }
                            _ => blended.push((
                                false,
                                Run {
                                    mesh: None,
                                    lod: 0,
                                    material: MaterialKey::texture(q.texture),
                                    double_sided: true,
                                    cutout: false,
                                    skinned: false,
                                    vertices: None,
                                    probe: None,
                                    glow: q.additive || q.flat,
                                    range: i..i + 1,
                                },
                            )),
                        }
                    }
                }
            }
            // Point and spot lights whose range doesn't reach the view are left out.
            let mut kept: Vec<usize> = view
                .lights
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    l.kind == LightKind::Directional
                        || (frustum.sphere(l.position, l.range)
                            && !fog_reach.is_some_and(|r| {
                                r.hides((
                                    l.position - Vec3::splat(l.range),
                                    l.position + Vec3::splat(l.range),
                                ))
                            }))
                })
                .map(|(i, _)| i)
                .collect();
            // The pipeline's cap (URP's): the main light (the brightest directional one) and
            // the nearest others.
            let cap = self.pipeline.max_additional_lights;
            if kept.len() > cap.saturating_add(1) {
                let strength = |k: &usize| view.lights[*k].color.iter().sum::<f32>();
                let main = kept
                    .iter()
                    .copied()
                    .filter(|&k| view.lights[k].kind == LightKind::Directional)
                    .max_by(|a, b| strength(a).total_cmp(&strength(b)));
                let eye = view.camera.position;
                let mut others: Vec<usize> =
                    kept.iter().copied().filter(|&k| Some(k) != main).collect();
                others.sort_by(|&a, &b| {
                    let d = |k: usize| match view.lights[k].kind {
                        LightKind::Directional => 0.0,
                        _ => view.lights[k].position.distance_squared(eye),
                    };
                    d(a).total_cmp(&d(b))
                });
                others.truncate(cap);
                kept = main.into_iter().chain(others).collect();
            }
            let drawn = opaque_runs
                .iter()
                .chain(blended.iter().filter(|(mesh, _)| *mesh).map(|(_, r)| r))
                .map(|r| r.range.len())
                .sum::<usize>();
            // The GPU's culling isn't read back: its batched shown entries count as drawn.
            let drawn = drawn
                + if gpu_view {
                    view.shared
                        .shown
                        .iter()
                        .filter(|&&p| {
                            self.shared_cache
                                .batch_of
                                .get(p as usize)
                                .is_some_and(|&b| b != shared_cache::NO_BATCH)
                        })
                        .count()
                } else {
                    0
                };
            let all_meshes = view.all_meshes().filter(known).count();
            let drawn_quads = blended
                .iter()
                .filter(|(mesh, _)| !*mesh)
                .map(|(_, r)| r.range.len())
                .sum::<usize>();
            self.stats.meshes += drawn;
            self.stats.culled_meshes += all_meshes - drawn + view.precull as usize;
            self.stats.quads += drawn_quads;
            self.stats.culled_quads += view.quads.len() - drawn_quads;
            self.stats.fog_culled += fog_hid.get();
            self.stats.lights += kept.len();
            self.stats.culled_lights += view.lights.len() - kept.len();
            let first_light = lights.len() as u32;
            lights.extend(kept.iter().map(|&k| &view.lights[k]).map(|l| {
                let (kind, spot) = match l.kind {
                    // A cookie's repeat, in the slot a spot light keeps its cone in.
                    LightKind::Directional => (0.0, {
                        let (size, scroll) =
                            l.cookie.map_or((0.0, [0.0; 2]), |c| (c.size, c.scroll));
                        [size, scroll[0], scroll[1], 0.0]
                    }),
                    LightKind::Point => (1.0, [0.0; 4]),
                    LightKind::Spot {
                        inner_degrees,
                        outer_degrees,
                    } => (
                        2.0,
                        [
                            (inner_degrees.min(outer_degrees).to_radians() / 2.0).cos(),
                            (outer_degrees.to_radians() / 2.0).cos(),
                            0.0,
                            0.0,
                        ],
                    ),
                    LightKind::Pyramid {
                        inner_degrees,
                        outer_degrees,
                        aspect,
                        right,
                    } => {
                        let (r0, u0) = spot_axes(l.direction.normalize_or(Vec3::NEG_Z));
                        (
                            2.0,
                            [
                                (inner_degrees.min(outer_degrees).to_radians() / 2.0).cos(),
                                (outer_degrees.to_radians() / 2.0).cos(),
                                aspect.max(1e-3),
                                right.dot(u0).atan2(right.dot(r0)),
                            ],
                        )
                    }
                    // Half its size, and its turn about its facing as a pyramid's.
                    LightKind::Area {
                        width,
                        height,
                        right,
                    } => {
                        let (r0, u0) = spot_axes(l.direction.normalize_or(Vec3::NEG_Z));
                        (
                            3.0,
                            [
                                width.max(1e-3) / 2.0,
                                height.max(1e-3) / 2.0,
                                0.0,
                                right.dot(u0).atan2(right.dot(r0)),
                            ],
                        )
                    }
                    // Half its length and its radius (its axis goes in `direction`).
                    LightKind::Tube { length, radius, .. } => {
                        (4.0, [length.max(0.0) / 2.0, radius.max(1e-3), 0.0, 0.0])
                    }
                    LightKind::Disc { radius } => (5.0, [radius.max(1e-3), 0.0, 0.0, 0.0]),
                };
                // A tube's axis where the others keep their facing.
                let dir = match l.kind {
                    LightKind::Tube { axis, .. } => axis.normalize_or(Vec3::X),
                    _ => l.direction,
                };
                GpuLight {
                    position: [l.position.x, l.position.y, l.position.z, kind],
                    direction: [dir.x, dir.y, dir.z, l.range],
                    color: [l.color[0], l.color[1], l.color[2], l.volumetric.max(0.0)],
                    spot,
                    mask: [l.culling_mask, 0, 0, 0],
                    shadow: self.shadow_plan.slot(l).map_or([-1.0, 0.0, 0.0, 0.0], |s| {
                        [
                            s.first as f32,
                            s.shadows.strength.clamp(0.0, 1.0),
                            // The PCF radius in texels: 0 is hard.
                            if s.shadows.soft && self.shadow_quality == ShadowQuality::All {
                                self.soft_shadow_radius.clamp(1, 2) as f32
                            } else {
                                0.0
                            },
                            s.texel_at_1m,
                        ]
                    }),
                    cookie: l
                        .cookie
                        .and_then(|c| self.decals.rect_of(c.texture))
                        .unwrap_or([0.0; 4]),
                }
            }));
            per_view.push((opaque_runs, blended, first_light..lights.len() as u32, kept));
        }
        frame_times::mark("pack");
        Self::upload(gpu, &mut self.quads, "world quads", &quads);
        // Gizmo lines, every view's after the one before.
        let mut line_ranges = Vec::with_capacity(views.len());
        let mut all_lines: Vec<GizmoLine> = Vec::new();
        for view in views {
            let start = all_lines.len() as u32;
            all_lines.extend_from_slice(&view.lines);
            line_ranges.push(start..all_lines.len() as u32);
        }
        if !all_lines.is_empty() {
            let bytes = std::mem::size_of_val(all_lines.as_slice()) as u64;
            if self.lines.size() < bytes {
                self.lines = Self::buffer(
                    gpu,
                    "world gizmo lines",
                    bytes.next_power_of_two(),
                    wgpu::BufferUsages::VERTEX,
                );
            }
            gpu.queue
                .write_buffer(&self.lines, 0, bytemuck::cast_slice(&all_lines));
        }
        // Fill triangles, the same way.
        let mut fill_ranges = Vec::with_capacity(views.len());
        let mut all_fills: Vec<FillVertex> = Vec::new();
        for view in views {
            let start = all_fills.len() as u32;
            all_fills.extend_from_slice(&view.fills);
            fill_ranges.push(start..all_fills.len() as u32);
        }
        if !all_fills.is_empty() {
            let bytes = std::mem::size_of_val(all_fills.as_slice()) as u64;
            if self.fills.size() < bytes {
                self.fills = Self::buffer(
                    gpu,
                    "world fills",
                    bytes.next_power_of_two(),
                    wgpu::BufferUsages::VERTEX,
                );
            }
            gpu.queue
                .write_buffer(&self.fills, 0, bytemuck::cast_slice(&all_fills));
        }
        let shape_runs: Vec<Vec<ShapeRun>> = views.iter().map(|v| v.shapes.clone()).collect();
        // Strokes, the same way.
        let mut stroke_ranges = Vec::with_capacity(views.len());
        let mut all_strokes: Vec<Stroke> = Vec::new();
        for view in views {
            let start = all_strokes.len() as u32;
            all_strokes.extend_from_slice(&view.strokes);
            stroke_ranges.push(start..all_strokes.len() as u32);
        }
        if !all_strokes.is_empty() {
            let bytes = std::mem::size_of_val(all_strokes.as_slice()) as u64;
            if self.strokes.size() < bytes {
                self.strokes = Self::buffer(
                    gpu,
                    "world strokes",
                    bytes.next_power_of_two(),
                    wgpu::BufferUsages::VERTEX,
                );
            }
            gpu.queue
                .write_buffer(&self.strokes, 0, bytemuck::cast_slice(&all_strokes));
        }
        self.upload_meshes(gpu, shared_len, &meshes);
        // The CPU's lists, then room for each GPU-culled view's (the cull pass writes them).
        let culled_views = gpu_culled.iter().filter(|c| **c).count();
        let layout = self.slot_layout();
        let room = culled_views * layout.room as usize;
        Self::upload_with_room(
            gpu,
            &mut self.mesh_index,
            "world mesh index",
            &mesh_index,
            room,
        );
        let cpu_index_len = mesh_index.len() as u32;
        frame_times::mark("upload");
        self.bone_pack.get_mut().upload(gpu, &mut self.bones);
        // The skinned meshes this pass placed first, skinned once for every pass after it too.
        if self
            .skinning
            .as_ref()
            .is_some_and(skinning::ComputeSkin::pending)
        {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            self.encode_skinning(gpu, &mut encoder);
            gpu.queue.submit([encoder.finish()]);
        }
        self.stats.bones = self.bone_pack.get_mut().len();
        if self.globals.size() < self.stride * views.len().max(1) as u64 {
            self.globals = Self::buffer(
                gpu,
                "world globals",
                self.stride * views.len().next_power_of_two() as u64,
                wgpu::BufferUsages::UNIFORM,
            );
        }
        let has_env = self.sky.is_some();
        let env = [
            f32::from(u8::from(has_env)),
            self.environment_intensity,
            (self.env_map.mips - 1) as f32,
            f32::from(u8::from(has_env && self.ambient_from_sky)),
        ];
        // Pre-exposure (real-world light units, the final pass): each camera's last exposure,
        // so real-world light stays inside the HDR target's range; the post pass divides it out.
        let hd = final_pass && self.physical_units;
        let pres: Vec<f32> = views
            .iter()
            .map(|view| {
                hd.then(|| self.bloom_pass.as_mut()?.pre_exposure(view.exposure_key))
                    .flatten()
                    .unwrap_or(1.0)
            })
            .collect();
        // Tiled light lists, for views with several lights (a pixel then loops over its tile's).
        let tile_data: Vec<Option<tiles::Tiles>> = views
            .iter()
            .enumerate()
            .map(|(i, view)| {
                let slice = &lights[per_view[i].2.start as usize..per_view[i].2.end as usize];
                // Many decals tile too (`M11-DCL-06`): a pixel tests only its tile's.
                let view_decals = self.decals.view(i).map_or(0, |d| d.len());
                if !self.tiled_lights
                    || (slice.len() < TILED_LIGHTS_MIN && view_decals < TILED_DECALS_MIN)
                {
                    return None;
                }
                let px = viewport_px(view.viewport, size)?;
                let items: Vec<tiles::TileLight> = slice
                    .iter()
                    .map(|l| tiles::TileLight {
                        // Kind 0 is directional; the rest reach as far as their range.
                        sphere: (l.position[3] > 0.5).then(|| {
                            (
                                Vec3::new(l.position[0], l.position[1], l.position[2]),
                                l.direction[3],
                            )
                        }),
                    })
                    .collect();
                let viewport = [px[0] as f32, px[1] as f32, px[2] as f32, px[3] as f32];
                let mut t = tiles::build(
                    &items,
                    view.camera.view_proj,
                    view.camera.position,
                    view.camera.forward,
                    viewport,
                );
                let spheres = self.decals.view(i).map_or(&[][..], |d| &d.spheres[..]);
                t.add_decals(spheres, view.camera.view_proj, viewport);
                Some(t)
            })
            .collect();
        frame_times::mark("tiles");
        for (i, view) in views.iter().enumerate() {
            let c = view.camera.clear;
            let p = view.camera.position;
            let count = per_view[i].2.len() as f32;
            let f = view.camera.forward;
            let mut globals = GpuGlobals {
                view_proj: view.camera.view_proj.to_cols_array_2d(),
                background: [
                    (c.r * c.a) as f32,
                    (c.g * c.a) as f32,
                    (c.b * c.a) as f32,
                    c.a as f32,
                ],
                camera: [p.x, p.y, p.z, 1.0],
                ambient: [view.ambient[0], view.ambient[1], view.ambient[2], count],
                shadow: [self.shadow_plan.cascades as f32, 0.0, 0.0, 0.0],
                cascade_texels: self.shadow_plan.cascade_texels,
                inv_view_proj: view.camera.view_proj.inverse().to_cols_array_2d(),
                viewport: viewport_px(view.viewport, size)
                    .map_or([0.0, 0.0, 1.0, 1.0], |p| p.map(|v| v as f32)),
                env,
                flags: [
                    f32::from(u8::from(view.skybox && has_env)),
                    size.0 as f32,
                    size.1 as f32,
                    f32::from(u8::from(view.grid)),
                ],
                clip: view.clip_plane.unwrap_or([0.0; 4]),
                view_dir: [f.x, f.y, f.z, f32::from(u8::from(view.camera.orthographic))],
                exposure: [pres[i], 0.0, 0.0, 0.0],
                ..Zeroable::zeroed()
            };
            globals.set_fog(self.pipeline_fog(view.fog).as_ref());
            globals.set_clouds(view.clouds.as_ref());
            if let Some(b) = &self.baked {
                globals.bake_min = [b.min.x, b.min.y, b.min.z, 1.0];
                globals.bake_scale = [1.0 / b.spacing, 0.0, 0.0, 0.0];
                globals.bake_dims = [b.dims[0] as f32, b.dims[1] as f32, b.dims[2] as f32, 0.0];
            }
            globals.set_fog_volumes(&view.fog_volumes);
            if let Some(t) = &tile_data[i] {
                globals.tiles = [
                    t.tile_px as f32,
                    t.tiles_x as f32,
                    t.slices as f32,
                    t.tiles_y as f32,
                ];
            }
            globals.time = [self.time, 0.0, 0.0, 0.0];
            gpu.queue.write_buffer(
                &self.globals,
                self.stride * i as u64,
                bytemuck::bytes_of(&globals),
            );
        }
        // One lights buffer per view (they differ), bound with the view.
        let light_buffers: Vec<wgpu::Buffer> = per_view
            .iter()
            .map(|(_, _, range, _)| {
                let slice = &lights[range.start as usize..range.end as usize];
                let mut buffer = Self::storage::<GpuLight>(gpu, "world lights", slice.len());
                Self::upload(gpu, &mut buffer, "world lights", slice);
                buffer
            })
            .collect();
        // Each view's offsets, then its light indices, then its decal masks, in one buffer.
        let tile_buffers: Vec<wgpu::Buffer> = tile_data
            .iter()
            .map(|t| match t {
                Some(t) => {
                    let words = t.words();
                    let mut buffer = Self::storage::<u32>(gpu, "tile lights", words.len());
                    Self::upload(gpu, &mut buffer, "tile lights", &words);
                    buffer
                }
                None => self.dummy_storage.clone(),
            })
            .collect();
        // Each view's decals (its camera's layers), in its own uniform.
        let decal_buffers: Vec<wgpu::Buffer> = (0..views.len())
            .map(|i| self.decals.view_buffer(gpu, i))
            .collect();
        frame_times::mark("globals");
        let globals_groups: Vec<wgpu::BindGroup> = light_buffers
            .iter()
            .zip(&tile_buffers)
            .zip(&decal_buffers)
            .map(|((lights, tile_buffer), view_decals)| {
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("world globals"),
                    layout: &self.globals_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.globals,
                                offset: 0,
                                size: wgpu::BufferSize::new(
                                    std::mem::size_of::<GpuGlobals>() as u64
                                ),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.quads.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.mesh_instances.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: lights.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.bones.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: tile_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.mesh_index.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wgpu::BindingResource::TextureView(&self.vat_atlas.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: view_decals.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: wgpu::BindingResource::TextureView(&self.decals.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            // The views' ambient occlusion, white where they have none.
                            resource: wgpu::BindingResource::TextureView(
                                self.ao_view.as_ref().unwrap_or(&self.white),
                            ),
                        },
                    ],
                })
            })
            .collect();
        // This frame's grab of the scene behind, for the materials that read it.
        self.scene_view = wants_scene.then(|| self.scene_grab.target(gpu, size));
        // Material bind groups: those of kept textures only are reused across frames;
        // ones with the frame's textures (panels, reflections) are made each time.
        let quality = (self.anisotropic, self.texture_mip_limit);
        if self.texture_quality != quality {
            self.texture_quality = quality;
            self.material_groups.clear();
        }
        let keys: std::collections::BTreeSet<MaterialKey> = per_view
            .iter()
            .flat_map(|(opaque, blended, ..)| opaque.iter().chain(blended.iter().map(|(_, r)| r)))
            .map(|r| r.material)
            .chain(std::iter::once(MaterialKey::default()))
            // GPU-culled batches draw with their keys' textures.
            .chain(
                self.shared_cache
                    .batches
                    .iter()
                    .filter(|_| gpu_culled.contains(&true))
                    .map(|b| b.key.1),
            )
            .collect();
        // The pipelines of each shader the frame's materials draw with.
        let used: std::collections::BTreeSet<u32> =
            keys.iter().map(|k| self.shader_of(k)).collect();
        let mut by_shader: HashMap<u32, Pipelines> = HashMap::new();
        for s in used {
            let p = self.pipelines(gpu, color_format, samples, s);
            by_shader.insert(s, p);
        }
        let mut frame_groups: HashMap<MaterialKey, wgpu::BindGroup> = HashMap::new();
        for key in keys {
            // Materials reading the scene behind bind this frame's grab.
            let per_frame = key.per_frame() || self.scene_slot(key.custom).is_some();
            if !per_frame && self.material_groups.contains_key(&key) {
                continue;
            }
            let group = self.material_group(gpu, key, textures, reflections);
            if per_frame {
                frame_groups.insert(key, group);
            } else {
                self.material_groups.insert(key, group);
            }
        }
        let group_for = |key: &MaterialKey| {
            frame_groups
                .get(key)
                .or_else(|| self.material_groups.get(key))
                .expect("made above")
        };
        let plain = group_for(&MaterialKey::default());
        // Each custom material's shader, as `shader_of` gives it (a copy: the draws below borrow
        // the renderer's parts one by one).
        let shader_ids: HashMap<u32, u32> = self
            .custom_materials
            .keys()
            .map(|&id| {
                let key = MaterialKey {
                    custom: id,
                    ..Default::default()
                };
                (id, self.shader_of(&key))
            })
            .collect();
        let pipelines_for = |key: &MaterialKey| {
            shader_ids
                .get(&key.custom)
                .and_then(|s| by_shader.get(s))
                .unwrap_or(&pipelines)
        };

        // Shadows and the environment: the sky's, and one per reflection probe.
        let lighting_group = |cube: &wgpu::TextureView| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("world lighting"),
                layout: &self.shadow_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.sun_shadows.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&self.local_shadows.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.shadow_matrices.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(cube),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.env_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(
                            self.baked
                                .as_ref()
                                .map_or(&self.baked_placeholder, |b| &b.view),
                        ),
                    },
                ],
            })
        };
        let shadow_group = lighting_group(&self.env_map.cube);
        let probe_groups: HashMap<u32, wgpu::BindGroup> = self
            .probe_maps
            .iter()
            .map(|(id, map)| (*id, lighting_group(&map.cube)))
            .collect();
        frame_times::mark("bind groups");
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        // The GPU culls the shared opaque meshes of its views first: each view's batches then
        // draw from its part of `mesh_index` with the arguments it wrote.
        let culled_at: Vec<usize> = (0..views.len()).filter(|&v| gpu_culled[v]).collect();
        let jobs: Vec<gpu_cull::CullJob> = culled_at
            .iter()
            .map(|&v| {
                let job = gpu_cull::CullJob::view(&views[v], self.lod_pick(&views[v].camera));
                match self.occlusion_source(v, &views[v], size, final_pass) {
                    Some(s) => job.with_occlusion(s.view_proj, s.viewport),
                    None => job,
                }
            })
            .collect();
        let job_slots = match (&mut self.gpu_cull, &self.hiz) {
            (Some(c), Some(h)) if !jobs.is_empty() => c.encode(
                gpu,
                &mut encoder,
                gpu_cull::CullFrame {
                    jobs: &jobs,
                    cache: &self.shared_cache,
                    layout: &layout,
                    out: &self.mesh_index,
                    out_base: cpu_index_len,
                    hiz: h.view(),
                },
            ),
            _ => None,
        };
        let mut first_slots: Vec<Option<u32>> = vec![None; views.len()];
        for (k, &v) in culled_at.iter().enumerate() {
            first_slots[v] = job_slots.as_ref().map(|s| s[k]);
        }
        // Views with light shafts fill their fog volumes first.
        let shafts = self.pipeline.volumetric_fog;
        let volume_groups: Vec<Option<wgpu::BindGroup>> = views
            .iter()
            .enumerate()
            .map(|(i, view)| {
                view.fog
                    .and_then(|f| f.volumetric)
                    .filter(|_| shafts)
                    .map(|v| {
                        let (poses, local_count) = local_poses(&view.lights);
                        let camera = volume::VolumeCamera {
                            view_proj: view.camera.view_proj,
                            position: view.camera.position,
                            forward: view.camera.forward,
                            orthographic: view.camera.orthographic,
                            distance: v.distance.max(1e-3),
                            reprojection: v.denoising.temporal(),
                            blend: 1.0 - v.history_weight.clamp(0.0, 0.98),
                            samples: v.samples.clamp(1, 8),
                            motion_samples: v.motion_samples.clamp(1, 8),
                            lights: view
                                .lights
                                .iter()
                                .filter(|l| {
                                    l.volumetric > 0.0
                                        && (l.kind == LightKind::Directional || l.shadows.is_some())
                                })
                                .fold(u64::from(self.shadow_plan.cascades), |k, l| {
                                    k.wrapping_mul(4)
                                        .wrapping_add(1 + u64::from(l.shadows.is_some()))
                                }),
                            local_poses: poses,
                            local_count,
                        };
                        self.volume.encode(
                            gpu,
                            &mut encoder,
                            i,
                            volume::SIZES[usize::from(v.detail.min(3))],
                            camera,
                            &globals_groups[i],
                            (self.stride * i as u64) as u32,
                            &shadow_group,
                        )
                    })
            })
            .collect();
        // With a grab of the scene behind (`scene_grab.rs`) the world pass is two: the opaque
        // things, then (after the grab) the see-through ones and the gizmo lines.
        // With ambient-only occlusion the depth pre-pass is a pass of its own, the occlusion worked
        // out from it before the lit pass (`ambient.rs`).
        #[derive(Clone, Copy, PartialEq)]
        enum Phase {
            Depth,
            Main,
            Blend,
        }
        let mut phases = Vec::with_capacity(3);
        if ao_on {
            phases.push(Phase::Depth);
        }
        phases.push(Phase::Main);
        if self.scene_view.is_some() {
            phases.push(Phase::Blend);
        }
        let ambient_views: Vec<ambient::AmbientView> = views
            .iter()
            .zip(&ao_params)
            .map(|(v, &params)| ambient::AmbientView {
                view_proj: v.camera.view_proj,
                camera: v.camera.position,
                viewport: viewport_px(v.viewport, size).unwrap_or([0; 4]),
                params,
            })
            .collect();
        let grab_views: Vec<scene_grab::GrabView> = views
            .iter()
            .map(|v| scene_grab::GrabView {
                view_proj: v.camera.view_proj,
                camera: v.camera.position,
                viewport: viewport_px(v.viewport, size).unwrap_or([0; 4]),
            })
            .collect();
        for (k, &phase) in phases.iter().enumerate() {
            let (first, last) = (k == 0, k + 1 == phases.len());
            // The depth pre-pass here (on its own, or ahead of the lit draws).
            let depth_here = phase == Phase::Depth || (phase == Phase::Main && !ao_on);
            if phase == Phase::Main && ao_on {
                self.ambient
                    .encode(gpu, &mut encoder, &depth, samples, size, &ambient_views);
            }
            if phase == Phase::Blend
                && let Some(into) = &self.scene_view
            {
                self.scene_grab.encode(
                    gpu,
                    &mut encoder,
                    &scene_grab::GrabFrame {
                        into,
                        color: color_view,
                        depth: &depth,
                        samples,
                        views: &grab_views,
                    },
                );
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world"),
                // With MSAA, draw into the multisampled target and resolve into the colour one.
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.as_ref().unwrap_or(color_view),
                    depth_slice: None,
                    resolve_target: msaa.as_ref().map(|_| color_view),
                    ops: wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        // The multisampled picture goes on into the second pass.
                        store: if msaa.is_some() && last {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(1.0)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: if keep_depth {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            for (i, (view, (opaque, blended, ..))) in views.iter().zip(&per_view).enumerate() {
                let Some(px) = viewport_px(view.viewport, size) else {
                    continue;
                };
                pass.set_viewport(
                    px[0] as f32,
                    px[1] as f32,
                    px[2] as f32,
                    px[3] as f32,
                    0.0,
                    1.0,
                );
                pass.set_scissor_rect(px[0], px[1], px[2], px[3]);
                pass.set_bind_group(0, &globals_groups[i], &[(self.stride * i as u64) as u32]);
                pass.set_bind_group(1, plain, &[]);
                pass.set_bind_group(2, &shadow_group, &[]);
                pass.set_bind_group(
                    3,
                    volume_groups[i].as_ref().unwrap_or(self.volume.empty()),
                    &[],
                );
                // The background (it clears this camera's depth too: before any depth is drawn).
                if first {
                    pass.set_pipeline(&pipelines.fill);
                    pass.draw(0..3, 0..1);
                }

                let prepass = self.depth_prepass || ao_on;
                let draw = |pass: &mut wgpu::RenderPass<'_>, run: &Run, blend: bool| {
                    let pipelines = pipelines_for(&run.material);
                    pass.set_bind_group(1, group_for(&run.material), &[]);
                    let lighting = run.probe.and_then(|id| probe_groups.get(&id));
                    pass.set_bind_group(2, lighting.unwrap_or(&shadow_group), &[]);
                    match run.mesh.and_then(|m| self.meshes.get(&m)) {
                        Some(mesh) => {
                            // Compute-skinned: the frame's two streams and their pipelines.
                            let compact = run.vertices.and_then(|first| {
                                Some((
                                    self.skinning.as_ref()?.streams(first),
                                    pipelines.compact.as_ref()?,
                                ))
                            });
                            if let Some(((positions, shading), c)) = compact {
                                let d = usize::from(run.double_sided);
                                pass.set_pipeline(match (run.glow, blend) {
                                    (true, _) => &c.glow,
                                    (false, true) => &c.blend[d],
                                    (false, false) if prepass => &c.after[d],
                                    (false, false) => &c.opaque[d],
                                });
                                pass.set_vertex_buffer(0, positions);
                                pass.set_vertex_buffer(1, shading);
                                pass.set_index_buffer(
                                    mesh.indices.slice(..),
                                    wgpu::IndexFormat::Uint32,
                                );
                                pass.draw_indexed(mesh.range(run.lod), 0, run.range.clone());
                                return;
                            }
                            pass.set_pipeline(match (run.glow, blend, run.double_sided) {
                                (false, false, d) if prepass && !run.skinned => {
                                    &pipelines.mesh_after[usize::from(d)]
                                }
                                (true, ..) => &pipelines.mesh_glow,
                                (false, b, d) if run.skinned => {
                                    &pipelines.skinned[usize::from(d) + 2 * usize::from(b)]
                                }
                                (false, true, false) => &pipelines.mesh_blend,
                                (false, true, true) => &pipelines.mesh_blend_double,
                                (false, false, false) => &pipelines.mesh,
                                (false, false, true) => &pipelines.mesh_double,
                            });
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            if let (true, Some(skin)) = (run.skinned, &mesh.skin) {
                                pass.set_vertex_buffer(1, skin.slice(..));
                            }
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(mesh.range(run.lod), 0, run.range.clone());
                        }
                        None if run.mesh.is_none() => {
                            pass.set_pipeline(if run.glow {
                                &pipelines.quad_glow
                            } else {
                                &pipelines.quad
                            });
                            pass.draw(0..6, run.range.clone());
                        }
                        None => {}
                    }
                };
                if phase != Phase::Blend {
                    if prepass && depth_here {
                        for run in opaque.iter().filter(|r| !r.skinned && !r.glow) {
                            let Some(mesh) = run.mesh.and_then(|m| self.meshes.get(&m)) else {
                                continue;
                            };
                            pass.set_bind_group(1, group_for(&run.material), &[]);
                            let p = pipelines_for(&run.material);
                            let d = usize::from(run.double_sided);
                            let compact = run.vertices.and_then(|first| {
                                Some((self.skinning.as_ref()?.streams(first), p.compact.as_ref()?))
                            });
                            match compact {
                                Some(((positions, shading), c)) => {
                                    pass.set_pipeline(&c.depth[d]);
                                    pass.set_vertex_buffer(0, positions);
                                    pass.set_vertex_buffer(1, shading);
                                }
                                None => {
                                    pass.set_pipeline(&p.mesh_depth[d]);
                                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                                }
                            }
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(mesh.range(run.lod), 0, run.range.clone());
                        }
                    }
                    // The GPU-culled batches: one indirect draw per level each, its instances what
                    // the cull pass found in view at that level (`gpu_cull.rs`).
                    let batches: Vec<(usize, &shared_cache::Batch, &MeshBuffers)> =
                        match (first_slots[i], &self.gpu_cull) {
                            (Some(_), Some(_)) => self
                                .shared_cache
                                .batches
                                .iter()
                                .enumerate()
                                .filter_map(|(b, batch)| {
                                    Some((b, batch, self.meshes.get(&batch.key.0)?))
                                })
                                .collect(),
                            _ => Vec::new(),
                        };
                    let indirect = self.gpu_cull.as_ref().map(|c| &c.indirect);
                    let args_at = |b: usize, l: u32| {
                        u64::from(first_slots[i].unwrap_or(0) + layout.slot(b, l))
                            * gpu_cull::ARGS_SIZE
                    };
                    if let (Some(indirect), true) = (indirect, prepass && depth_here) {
                        for &(b, batch, mesh) in &batches {
                            let double = batch.key.2;
                            pass.set_bind_group(1, group_for(&batch.key.1), &[]);
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.set_pipeline(
                                &pipelines_for(&batch.key.1).mesh_depth[usize::from(double)],
                            );
                            for l in 0..layout.levels(b) {
                                pass.draw_indexed_indirect(indirect, args_at(b, l));
                            }
                        }
                    }
                    // The depth pass draws nothing more (a lit pass always follows it).
                    if phase == Phase::Depth {
                        continue;
                    }
                    for run in opaque {
                        draw(&mut pass, run, false);
                    }
                    if let Some(indirect) = indirect {
                        pass.set_bind_group(2, &shadow_group, &[]);
                        for &(b, batch, mesh) in &batches {
                            let double = usize::from(batch.key.2);
                            let pipelines = pipelines_for(&batch.key.1);
                            pass.set_bind_group(1, group_for(&batch.key.1), &[]);
                            pass.set_pipeline(if prepass {
                                &pipelines.mesh_after[double]
                            } else if double == 1 {
                                &pipelines.mesh_double
                            } else {
                                &pipelines.mesh
                            });
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            for l in 0..layout.levels(b) {
                                pass.draw_indexed_indirect(indirect, args_at(b, l));
                            }
                        }
                    }
                    // The grid is see-through: over the opaque meshes, under the blended ones.
                    if view.grid {
                        pass.set_bind_group(1, plain, &[]);
                        pass.set_bind_group(2, &shadow_group, &[]);
                        pass.set_pipeline(&pipelines.grid);
                        pass.draw(0..3, 0..1);
                    }
                    // 2D shapes before the see-through things (sprites and text show over them):
                    // each shape's fill then its outline, in order; without runs, every fill then
                    // every outline.
                    let (fills, strokes) = (fill_ranges[i].clone(), stroke_ranges[i].clone());
                    if !fills.is_empty() || !strokes.is_empty() {
                        pass.set_bind_group(1, plain, &[]);
                        pass.set_bind_group(2, &shadow_group, &[]);
                        let whole = [ShapeRun {
                            fills: 0..fills.len() as u32,
                            strokes: 0..strokes.len() as u32,
                        }];
                        let runs = if shape_runs[i].is_empty() {
                            &whole[..]
                        } else {
                            &shape_runs[i][..]
                        };
                        for run in runs {
                            if !run.fills.is_empty() {
                                pass.set_vertex_buffer(0, self.fills.slice(..));
                                pass.set_pipeline(&pipelines.fills);
                                pass.draw(
                                    fills.start + run.fills.start..fills.start + run.fills.end,
                                    0..1,
                                );
                            }
                            if !run.strokes.is_empty() {
                                pass.set_vertex_buffer(0, self.strokes.slice(..));
                                pass.set_pipeline(&pipelines.strokes);
                                pass.draw(
                                    0..6,
                                    strokes.start + run.strokes.start
                                        ..strokes.start + run.strokes.end,
                                );
                            }
                        }
                    }
                } // the opaque phase
                if !last {
                    continue;
                }
                for (_, run) in blended {
                    draw(&mut pass, run, true);
                }
                // Gizmo lines last: hidden parts faint first, then the visible ones.
                let range = line_ranges[i].clone();
                if !range.is_empty() {
                    pass.set_bind_group(1, plain, &[]);
                    pass.set_bind_group(2, &shadow_group, &[]);
                    pass.set_vertex_buffer(0, self.lines.slice(..));
                    pass.set_pipeline(&pipelines.lines_hidden);
                    pass.draw(0..6, range.clone());
                    pass.set_pipeline(&pipelines.lines);
                    pass.draw(0..6, range);
                }
            }
        }
        // HDR effects change the HDR picture in place, before bloom and tonemapping read it.
        if hdr_chain && let Some(hdr_view) = &hdr {
            self.post_chain
                .get_or_insert_with(|| post::PostChain::new(gpu))
                .encode_hdr(
                    gpu,
                    &mut encoder,
                    &post::PostFrame {
                        views,
                        target: hdr_view,
                        format: bloom::HDR_FORMAT,
                        size,
                        depth: &depth,
                        multisampled: samples > 1,
                        time: self.post_time,
                        frame: self.post_frame,
                    },
                );
        }
        if post && let Some(pass) = self.bloom_pass.as_mut() {
            let out = fxaa_input
                .as_ref()
                .or(chain_input.as_ref())
                .unwrap_or(target.view);
            let out = RenderTarget {
                view: out,
                format: target.format,
                size,
                scale: target.scale,
            };
            // Each view with its camera's exposure, the biggest first (it covers the rest).
            let mut order: Vec<usize> = (0..views.len()).collect();
            if let Some(m) = main {
                order.retain(|&i| i != m);
                order.insert(0, m);
            }
            let exposure_views: Vec<bloom::ExposureView> = order
                .iter()
                .filter_map(|&i| {
                    let rect = viewport_px(views[i].viewport, size)?;
                    Some(bloom::ExposureView {
                        key: views[i].exposure_key,
                        rect,
                    })
                })
                .collect();
            pass.encode(
                gpu,
                &mut encoder,
                &out,
                bloom.as_ref(),
                grading,
                &exposure_views,
            );
            if fxaa && let Some(f) = self.fxaa.as_mut() {
                let to = chain_input.as_ref().unwrap_or(target.view);
                f.encode(gpu, &mut encoder, to, size, target.format);
            }
            if chain && let Some(c) = self.post_chain.as_mut() {
                c.encode(
                    gpu,
                    &mut encoder,
                    &post::PostFrame {
                        views,
                        target: target.view,
                        format: target.format,
                        size,
                        depth: &depth,
                        multisampled: samples > 1,
                        time: self.post_time,
                        frame: self.post_frame,
                    },
                );
            }
        }
        // The depth pyramid of the views with occlusion culling, for the next frame's cull.
        if occluding && let Some(h) = self.hiz.as_mut() {
            let sources = views
                .iter()
                .map(|v| {
                    v.occlusion_culling.then_some(hiz::Source {
                        key: v.exposure_key,
                        viewport: v.viewport,
                        view_proj: v.camera.view_proj,
                    })
                })
                .collect();
            h.build(gpu, &mut encoder, &depth, samples, size, sources);
        }
        frame_times::mark("encode");
        gpu.queue.submit([encoder.finish()]);
        frame_times::mark("submit");
        if post && let Some(pass) = self.bloom_pass.as_mut() {
            pass.after_submit(gpu);
        }
        frame_times::end_frame();
    }
}

/// The shadowed spot and point lights the light volume shows, and how many there are: it trusts
/// its history less as they move.
fn local_poses(lights: &[Light]) -> ([volume::LocalPose; volume::LOCAL_POSES], usize) {
    let mut poses = [volume::LocalPose::default(); volume::LOCAL_POSES];
    let mut n = 0;
    for l in lights
        .iter()
        .filter(|l| l.kind != LightKind::Directional && l.shadows.is_some() && l.volumetric > 0.0)
    {
        if let Some(p) = poses.get_mut(n) {
            *p = volume::LocalPose {
                position: l.position,
                direction: l.direction,
                range: l.range,
            };
        }
        n += 1;
    }
    (poses, n)
}

/// `view` seen in `mirror`: the camera reflected in its plane, and everything behind the
/// plane clipped away. The projection is flipped left to right so triangles keep their
/// winding (the reflection flips it once, the flip back); the mirror samples it flipped.
fn reflection_view(view: &WorldView, mirror: Mirror) -> WorldView {
    let n = mirror.normal.normalize_or(Vec3::Y);
    let d = -n.dot(mirror.point);
    // Reflection in the plane: x - 2 (n · x + d) n.
    let reflect = Mat4::from_cols(
        (Vec3::X - 2.0 * n.x * n).extend(0.0),
        (Vec3::Y - 2.0 * n.y * n).extend(0.0),
        (Vec3::Z - 2.0 * n.z * n).extend(0.0),
        (-2.0 * d * n).extend(1.0),
    );
    let flip = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    let mut v = view.clone();
    v.grid = false;
    v.lines.clear();
    v.meshes
        .retain(|m| m.mirror.is_none() && in_mask(mirror.culling_mask, m.layer));
    v.quads.retain(|q| in_mask(mirror.culling_mask, q.layer));
    v.camera.view_proj = flip * view.camera.view_proj * reflect;
    v.camera.position = reflect.transform_point3(view.camera.position);
    v.camera.forward = reflect.transform_vector3(view.camera.forward);
    // Keep only what's in front of the mirror; a hair past the plane hides the seam.
    v.clip_plane = Some([n.x, n.y, n.z, d + 1e-3]);
    v
}

/// A normalized viewport in whole pixels inside the target (`None` when empty).
fn viewport_px(v: [f32; 4], size: (u32, u32)) -> Option<[u32; 4]> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let x0 = (v[0] * w).round().clamp(0.0, w);
    let y0 = (v[1] * h).round().clamp(0.0, h);
    let x1 = ((v[0] + v[2]) * w).round().clamp(0.0, w);
    let y1 = ((v[1] + v[3]) * h).round().clamp(0.0, h);
    (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// A normalized viewport's size in pixels, for a camera's aspect ratio.
pub fn viewport_size(v: [f32; 4], size: (u32, u32)) -> (u32, u32) {
    viewport_px(v, size).map_or((1, 1), |p| (p[2], p[3]))
}
