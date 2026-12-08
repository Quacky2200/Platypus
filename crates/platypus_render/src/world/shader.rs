// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Custom surface shaders (`M11-SHD-*`): a game's WGSL gives a `surface` function (the material's
//! own surface in, the one to light out), a `vertex` function (where each vertex goes in the
//! world, for wind and waves) and a `Properties` struct (its materials' values), any of them left
//! out; the engine does the rest (lights, shadows, fog, reflections), as Unity's surface shaders.
//!
//! A shader's source is the game's code followed by `world.wgsl` with its `custom-shader` part
//! swapped for defaults of what the game left out, so errors name the game's own lines. naga
//! checks it on the CPU ([`shader_info`]), which also gives the properties' layout for packing a
//! material's values ([`pack`]) into its uniform (group 1, binding 8, [`PROPERTIES_SIZE`] bytes).

use super::{DEPTH_FORMAT, SKIN_ATTRIBUTES, SkinVertex, VERTEX_ATTRIBUTES, Vertex};

/// A material's values: one uniform this many bytes long.
pub const PROPERTIES_SIZE: usize = 256;

const BEGIN: &str = "// <custom-shader>";
const END: &str = "// </custom-shader>";

/// One of a shader's properties: its name, what it holds and where in the material's uniform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderProperty {
    pub name: String,
    pub kind: PropertyKind,
    pub offset: u32,
}

/// What a property holds: a number, or a vector of 2 to 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    F32(u8),
    I32(u8),
    U32(u8),
}

impl PropertyKind {
    /// How many numbers it holds.
    pub fn components(self) -> usize {
        let (Self::F32(n) | Self::I32(n) | Self::U32(n)) = self;
        usize::from(n)
    }
}

/// Shaders the engine brings, named `builtin:<name>` where a material names a shader file.
pub const BUILTINS: &[(&str, &str)] = &[
    ("water", include_str!("builtin/water.wgsl")),
    ("terrain", include_str!("builtin/terrain.wgsl")),
    ("grass", include_str!("builtin/grass.wgsl")),
];

/// The source of the engine's shader at `path` (`builtin:water`), none for a game file.
pub fn builtin(path: &str) -> Option<&'static str> {
    let name = path.strip_prefix("builtin:")?;
    BUILTINS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// The source of a shader made from a game's WGSL.
pub fn compose(user: &str) -> String {
    let world = include_str!("world.wgsl");
    let (Some(begin), Some(end)) = (world.find(BEGIN), world.find(END)) else {
        unreachable!("world.wgsl marks its custom-shader part");
    };
    let mut defaults = String::from("const CUSTOM_SHADER: bool = true;\n");
    if !defines(user, "struct", "Properties") {
        defaults.push_str("struct Properties {\n    unused: vec4<f32>,\n};\n");
    }
    if !defines(user, "fn", "surface") {
        defaults.push_str("fn surface(in: SurfaceIn, s: Surface) -> Surface {\n    return s;\n}\n");
    }
    if !defines(user, "fn", "vertex") {
        defaults.push_str("fn vertex(v: VertexIn) -> vec3<f32> {\n    return v.world;\n}\n");
    }
    if !defines(user, "fn", "lighting") {
        defaults.push_str(
            "fn lighting(li: LightIn) -> LightOut {\n    return standard_lighting(li);\n}\n",
        );
    }
    // The material's two textures for the shader (`Material.setTexture`): declared under the
    // names the game gives them, or these.
    for (slot, binding) in TEXTURE_BINDINGS.iter().enumerate() {
        if !declares_binding(user, *binding) {
            defaults.push_str(&format!(
                "@group(1) @binding({binding}) var shader_tex{slot}: texture_2d<f32>;\n"
            ));
        }
    }
    format!(
        "{user}\n{}{defaults}{}",
        &world[..begin],
        &world[end + END.len()..]
    )
}

/// The material group's bindings of a custom shader's own textures (`M11-SHD-05`): a game's WGSL
/// declares them as `@group(1) @binding(10) var ramp: texture_2d<f32>;` (and 11), sampled with
/// `samp`, and a material sets them by that name (`Material.setTexture("ramp", texture)`).
pub const TEXTURE_BINDINGS: [u32; 2] = [10, 11];

/// Whether `source` declares a variable at `@group(1) @binding(binding)`.
fn declares_binding(source: &str, binding: u32) -> bool {
    let needle = format!("@binding({binding})");
    source
        .lines()
        .any(|l| l.contains(&needle) && l.contains("@group(1)"))
}

/// The names a game's shader gives its two material textures (by slot; `None`: not used).
pub fn texture_names(user: &str) -> [Option<String>; 2] {
    TEXTURE_BINDINGS.map(|binding| {
        let needle = format!("@binding({binding})");
        let line = user
            .lines()
            .find(|l| l.contains(&needle) && l.contains("@group(1)"))?;
        // `... var name: texture_2d<f32>;`
        let after = line.split("var").nth(1)?;
        let name = after.split(':').next()?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// Whether `source` declares `keyword name` (a struct or function) at the start of a line.
fn defines(source: &str, keyword: &str, name: &str) -> bool {
    source.lines().any(|line| {
        let mut words = line
            .trim_start()
            .split(|c: char| c.is_whitespace() || c == '(' || c == '{');
        words.next() == Some(keyword) && words.find(|w| !w.is_empty()) == Some(name)
    })
}

/// Checks a game's shader (`path` names it in errors) and gives its properties.
pub fn shader_info(user: &str, path: &str) -> Result<Vec<ShaderProperty>, String> {
    use wgpu::naga;
    let source = compose(user);
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|e| e.emit_to_string_with_path(&source, path))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string_with_path(&source, path))?;
    if !defines(user, "struct", "Properties") {
        return Ok(Vec::new());
    }
    let Some((_, ty)) = module
        .types
        .iter()
        .find(|(_, t)| t.name.as_deref() == Some("Properties"))
    else {
        return Ok(Vec::new());
    };
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        return Err(format!("{path}: `Properties` must be a struct"));
    };
    if *span as usize > PROPERTIES_SIZE {
        return Err(format!(
            "{path}: `Properties` takes {span} bytes; a material holds {PROPERTIES_SIZE}"
        ));
    }
    members
        .iter()
        .map(|m| {
            let name = m.name.clone().unwrap_or_default();
            let (scalar, n) = match module.types[m.ty].inner {
                naga::TypeInner::Scalar(s) => (s, 1),
                naga::TypeInner::Vector { size, scalar } => (scalar, size as u8),
                _ => {
                    return Err(format!(
                        "{path}: property `{name}` must be a number or a vector of numbers"
                    ));
                }
            };
            let kind = match (scalar.kind, scalar.width) {
                (naga::ScalarKind::Float, 4) => PropertyKind::F32(n),
                (naga::ScalarKind::Sint, 4) => PropertyKind::I32(n),
                (naga::ScalarKind::Uint, 4) => PropertyKind::U32(n),
                _ => return Err(format!("{path}: property `{name}` must be f32, i32 or u32")),
            };
            Ok(ShaderProperty {
                name,
                kind,
                offset: m.offset,
            })
        })
        .collect()
}

/// A material's uniform: each property's value (by name, up to four numbers; missing ones are 0).
pub fn pack(properties: &[ShaderProperty], values: &[(String, [f32; 4])]) -> Vec<u8> {
    let mut out = vec![0u8; PROPERTIES_SIZE];
    for p in properties {
        let Some((_, v)) = values.iter().find(|(name, _)| *name == p.name) else {
            continue;
        };
        for (k, x) in v.iter().take(p.kind.components()).enumerate() {
            let bytes = match p.kind {
                PropertyKind::F32(_) => x.to_le_bytes(),
                PropertyKind::I32(_) => (*x as i32).to_le_bytes(),
                PropertyKind::U32(_) => (x.max(0.0) as u32).to_le_bytes(),
            };
            let at = p.offset as usize + k * 4;
            if let Some(slot) = out.get_mut(at..at + 4) {
                slot.copy_from_slice(&bytes);
            }
        }
    }
    out
}

/// The pipelines that draw casters into shadow maps: plain (only the globals), skinned and cut-out
/// (which binds the material, group 1). A custom shader's skinned casters bind it too: its
/// `vertex` may read the material's properties.
#[derive(Clone)]
pub(super) struct ShadowPipelines {
    pub plain: wgpu::RenderPipeline,
    pub skinned: wgpu::RenderPipeline,
    pub cutout: wgpu::RenderPipeline,
    /// Compute-skinned casters (`M11-SKN-02`): from their positions alone, or (cut-out) with
    /// their shading stream for the uv.
    pub plain_compact: wgpu::RenderPipeline,
    pub cutout_compact: wgpu::RenderPipeline,
}

impl ShadowPipelines {
    pub fn new(
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        globals: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
        custom: bool,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Self {
        let globals_only = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world shadow casters"),
            bind_group_layouts: &[Some(globals)],
            immediate_size: 0,
        });
        let with_material = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world cut-out casters"),
            bind_group_layouts: &[Some(globals), Some(material)],
            immediate_size: 0,
        });
        let mesh = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let skin = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &SKIN_ATTRIBUTES,
        };
        let compact = super::compact_layouts();
        let make = |label: &str,
                    layout: &wgpu::PipelineLayout,
                    entry: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                    fragment: Option<&str>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                // Both sides cast: planes and open meshes have no back to cast from.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    // Slope-scaled bias against shadow acne.
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                fragment: fragment.map(|entry| wgpu::FragmentState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache,
            })
        };
        Self {
            plain: make(
                "world shadow casters",
                &globals_only,
                "vs_shadow",
                &[Some(mesh.clone())],
                None,
            ),
            // Skinned casters go through their bones.
            skinned: make(
                "world skinned shadow casters",
                if custom {
                    &with_material
                } else {
                    &globals_only
                },
                "vs_shadow_skinned",
                &[Some(mesh.clone()), Some(skin)],
                None,
            ),
            // Cut-out casters test their surface's alpha, so their holes let light through.
            cutout: make(
                "world cut-out casters",
                &with_material,
                "vs_shadow_cutout",
                &[Some(mesh)],
                Some("fs_shadow_cutout"),
            ),
            plain_compact: make(
                "world compute-skinned shadow casters",
                &globals_only,
                "vs_shadow",
                &[Some(compact[0].clone())],
                None,
            ),
            cutout_compact: make(
                "world compute-skinned cut-out casters",
                &with_material,
                "vs_shadow_cutout",
                &compact.clone().map(Some),
                Some("fs_shadow_cutout"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOON: &str = "
struct Properties {
    tint: vec4<f32>,
    bands: f32,
    wave: vec2<f32>,
    flags: u32,
};

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    o.albedo = floor(s.albedo * props.bands) / props.bands * props.tint.rgb;
    return o;
}

fn vertex(v: VertexIn) -> vec3<f32> {
    return v.world + vec3<f32>(sin(g.time.x + v.world.x) * props.wave.x, 0.0, 0.0);
}
";

    // M11-SHD-01
    #[test]
    fn a_shader_gives_its_properties_layout() {
        let props = shader_info(TOON, "toon.wgsl").expect("compiles");
        let at = |name: &str| props.iter().find(|p| p.name == name).unwrap();
        assert_eq!(at("tint").kind, PropertyKind::F32(4));
        assert_eq!(at("tint").offset, 0);
        assert_eq!(at("bands").offset, 16);
        assert_eq!(at("wave").kind, PropertyKind::F32(2));
        assert_eq!(at("wave").offset, 24);
        assert_eq!(at("flags").kind, PropertyKind::U32(1));
        let bytes = pack(
            &props,
            &[
                ("bands".into(), [4.0, 0.0, 0.0, 0.0]),
                ("tint".into(), [1.0, 0.5, 0.25, 1.0]),
                ("flags".into(), [3.0, 0.0, 0.0, 0.0]),
            ],
        );
        assert_eq!(bytes.len(), PROPERTIES_SIZE);
        let f = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!([f(0), f(4), f(8), f(12), f(16)], [1.0, 0.5, 0.25, 1.0, 4.0]);
        assert_eq!(f(24), 0.0, "a missing value is 0");
        assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 3);
    }

    // M11-SHD-01
    #[test]
    fn a_shader_may_leave_parts_out_and_errors_name_its_own_lines() {
        assert_eq!(shader_info("", "empty.wgsl"), Ok(Vec::new()));
        let only_vertex = "fn vertex(v: VertexIn) -> vec3<f32> { return v.world * 2.0; }";
        assert_eq!(shader_info(only_vertex, "grow.wgsl"), Ok(Vec::new()));
        let broken = "fn surface(in: SurfaceIn, s: Surface) -> Surface {\n    return 1.0;\n}\n";
        let error = shader_info(broken, "broken.wgsl").unwrap_err();
        assert!(error.contains("broken.wgsl:2"), "{error}");
        let big = "struct Properties { a: array<vec4<f32>, 17> };";
        assert!(shader_info(big, "big.wgsl").is_err());
    }

    // M11-SHD-01
    #[test]
    fn the_examples_shaders_compile() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/shaders/assets/shaders");
        let mut n = 0;
        for entry in std::fs::read_dir(&dir).expect("examples/shaders") {
            let path = entry.unwrap().path();
            let name = path.display().to_string();
            let source = match path.extension().and_then(|e| e.to_str()) {
                Some("wgsl") => std::fs::read_to_string(&path).unwrap(),
                // Shader graphs are compiled to WGSL first (M11-SHD-06).
                Some("shadergraph") => {
                    let text = std::fs::read_to_string(&path).unwrap();
                    super::super::shader_graph::compile(&text, &name)
                        .unwrap_or_else(|e| panic!("{e}"))
                }
                _ => continue,
            };
            if let Err(e) = shader_info(&source, &name) {
                panic!("{e}");
            }
            n += 1;
        }
        assert!(n >= 5);
    }

    // M11-WAT-01
    #[test]
    fn the_engines_own_shaders_compile_and_name_their_properties() {
        assert!(builtin("shaders/water.wgsl").is_none(), "a game file");
        assert!(builtin("builtin:nothing").is_none());
        for (name, _) in BUILTINS {
            let path = format!("builtin:{name}");
            let source = builtin(&path).expect("found by its path");
            let props = shader_info(source, &path).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(!props.is_empty(), "{path} has properties");
        }
        let water = shader_info(builtin("builtin:water").unwrap(), "water").unwrap();
        let names: Vec<&str> = water.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["deep", "shallow", "foam", "waves", "look", "optics"]
        );
        // Its texture named `scene` reads the scene behind it (`M11-WAT-02`).
        assert_eq!(
            texture_names(builtin("builtin:water").unwrap()),
            [None, Some("scene".to_owned())]
        );
        let terrain = shader_info(builtin("builtin:terrain").unwrap(), "terrain").unwrap();
        let names: Vec<&str> = terrain.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "sand", "grass", "rock", "snow", "levels", "detail", "layers", "tiling"
            ]
        );
        // Its splat map (`M11-TER-04`).
        assert_eq!(
            texture_names(builtin("builtin:terrain").unwrap()),
            [Some("splat".to_owned()), None]
        );
        let grass = shader_info(builtin("builtin:grass").unwrap(), "grass").unwrap();
        let names: Vec<&str> = grass.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "root", "tip", "wind", "fade", "push0", "push1", "push2", "push3"
            ]
        );
    }
}
