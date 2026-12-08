// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Water over the scene behind it (`M11-WAT-02`): the engine's water shader reads a grab of the
//! opaque scene (`scene_grab.rs`) to refract it, colour it by depth and foam at the shore.

use platypus_core::glam::{Mat4, Vec3};
use platypus_render::testing::shared_gpu;
use platypus_render::world::shader;
use platypus_render::{
    ALL_LAYERS, Color, Light, LightKind, MeshInstance, OffscreenTarget, RenderMode, RenderTarget,
    WorldCamera, WorldRenderer, WorldView, primitive_id, wgpu,
};

const SIZE: (u32, u32) = (200, 150);

fn camera() -> WorldCamera {
    WorldCamera::perspective(
        platypus_core::glam::camera::rh::view::look_at_mat4(
            Vec3::new(0.0, 5.0, 3.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::Y,
        )
        .inverse(),
        55.0,
        0.1,
        100.0,
        SIZE,
        Color::rgb(0.0, 0.0, 0.0),
    )
}

/// A red floor rising towards the camera (y = -1.6 + 0.68 z: out of the water past z 2.3, 2.3 m
/// under at z -1), under a still sheet of water at y 0 (material 7), lit from above.
fn pool(water: bool) -> WorldView {
    let mut v = WorldView::new(camera(), [0.0, 0.0, 1.0, 1.0]);
    v.meshes = vec![MeshInstance {
        mesh: primitive_id("plane").unwrap(),
        model: Mat4::from_translation(Vec3::new(0.0, -1.6, 0.0))
            * Mat4::from_rotation_x(-0.6)
            * Mat4::from_scale(Vec3::splat(1.2)),
        color: [0.8, 0.1, 0.1, 1.0],
        ..Default::default()
    }];
    if water {
        v.meshes.push(MeshInstance {
            mesh: primitive_id("plane").unwrap(),
            model: Mat4::from_scale(Vec3::splat(2.0)),
            color: [1.0; 4],
            material: 7,
            mode: RenderMode::Transparent,
            ..Default::default()
        });
    }
    v.lights = vec![Light {
        kind: LightKind::Directional,
        color: [2.0, 2.0, 2.0],
        position: Vec3::ZERO,
        direction: Vec3::NEG_Y,
        range: 0.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie: None,
    }];
    v.ambient = [0.2, 0.2, 0.2];
    v
}

fn render(world: &mut WorldRenderer, gpu: &platypus_render::Gpu, view: WorldView) -> Vec<u8> {
    let target =
        OffscreenTarget::with_format(gpu, SIZE.0, SIZE.1, wgpu::TextureFormat::Rgba8UnormSrgb);
    let tv = target.view().unwrap();
    let rt = RenderTarget {
        view: &tv,
        format: target.format(),
        size: SIZE,
        scale: 1.0,
    };
    world.render_views(gpu, &rt, &[view], &[]);
    target.read_pixels(gpu).unwrap()
}

fn at(pixels: &[u8], p: Vec3) -> [u8; 4] {
    let c = camera().view_proj.project_point3(p);
    let (x, y) = (
        ((c.x * 0.5 + 0.5) * SIZE.0 as f32) as u32,
        ((0.5 - c.y * 0.5) * SIZE.1 as f32) as u32,
    );
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// How red against green and blue a pixel is (the floor shows through by this).
fn redness(p: [u8; 4]) -> i32 {
    i32::from(p[0]) - (i32::from(p[1]) + i32::from(p[2])) / 2
}

// M11-WAT-02
#[test]
fn water_shows_the_floor_under_it_fading_with_depth_and_foams_at_the_shore() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    let source = shader::builtin("builtin:water").unwrap();
    let props = world
        .set_shader(&gpu, 1, source, "builtin:water")
        .expect("the water shader compiles");
    let still = |murk: f32, foam: f32| {
        shader::pack(
            &props,
            &[
                ("deep".into(), [0.0, 0.05, 0.15, 1.0]),
                ("shallow".into(), [0.0, 0.1, 0.2, 1.0]),
                ("foam".into(), [1.0, 1.0, 1.0, foam]),
                ("waves".into(), [0.0, 5.0, 1.0, 0.0]),
                ("look".into(), [0.2, 0.75, 0.0, 0.0]),
                ("optics".into(), [murk, 0.0, 0.4, 0.0]),
            ],
        )
    };
    world.set_material(&gpu, 7, 1, &still(1.2, 0.0), [None, None]);
    let dry = render(&mut world, &gpu, pool(false));
    let wet = render(&mut world, &gpu, pool(true));
    if let Ok(dir) = std::env::var("PLATYPUS_WATER_SHOTS") {
        let mut both = dry.clone();
        both.extend_from_slice(&wet);
        let path = std::path::Path::new(&dir).join("water.png");
        platypus_render::testing::write_png(&path, SIZE.0, SIZE.1 * 2, &both).unwrap();
    }
    // Where the floor is shallow (half a metre down, near the shore) it shows through red; where
    // it is deep the water's own dark blue has taken over.
    // (The view rays cross 0.65 m and 3 m of water there, 0.15 m at the shore.)
    let (shallow, deep) = (Vec3::new(0.0, 0.0, 1.6), Vec3::new(0.0, 0.0, 0.0));
    let shore = Vec3::new(0.0, 0.0, 2.15);
    assert!(
        redness(at(&dry, shallow)) > 60,
        "a red floor: {:?}",
        at(&dry, shallow)
    );
    assert!(
        redness(at(&wet, shallow)) > 0,
        "the shallow floor shows: {:?}",
        at(&wet, shallow)
    );
    assert!(
        redness(at(&wet, deep)) < redness(at(&wet, shallow)) - 20,
        "deep water hides it: {:?} vs {:?}",
        at(&wet, deep),
        at(&wet, shallow)
    );
    // Clearer water: the deep floor shows more.
    world.set_material(&gpu, 7, 1, &still(0.2, 0.0), [None, None]);
    let clear = render(&mut world, &gpu, pool(true));
    assert!(
        redness(at(&clear, deep)) > redness(at(&wet, deep)) + 15,
        "clear {:?} vs murky {:?}",
        at(&clear, deep),
        at(&wet, deep)
    );
    // Foam where the floor comes within 0.4 m of the surface: the edge by the shore turns white,
    // the deep water doesn't.
    world.set_material(&gpu, 7, 1, &still(1.2, 1.0), [None, None]);
    let foamy = render(&mut world, &gpu, pool(true));
    let f = at(&foamy, shore);
    assert!(
        f[1] > at(&wet, shore)[1] + 40 && f[2] > at(&wet, shore)[2] + 40,
        "white foam at the shore: {f:?} (was {:?})",
        at(&wet, shore)
    );
    let d = at(&foamy, deep);
    assert!(d[1] < 150, "no foam out deep: {d:?}");
    // With MSAA the grab reads the multisampled depth: the same picture, near enough.
    world.set_material(&gpu, 7, 1, &still(1.2, 0.0), [None, None]);
    world.msaa = 4;
    let smooth = render(&mut world, &gpu, pool(true));
    world.msaa = 1;
    for p in [shallow, deep] {
        let (a, b) = (at(&smooth, p), at(&wet, p));
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 6),
            "{p}: msaa {a:?} vs {b:?}"
        );
    }
}

// M11-TER-04
//
// The terrain shader with painted layers: a floor whose splat map is all layer 2 (rock, tinted
// red here) draws red where the height bands would draw it green.
#[test]
fn painted_terrain_layers_colour_the_ground_by_their_splat_map() {
    use platypus_render::{TextureData, TextureFilter, TextureWrap};
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    let source = shader::builtin("builtin:terrain").unwrap();
    let props = world
        .set_shader(&gpu, 2, source, "builtin:terrain")
        .expect("the terrain shader compiles");
    // A 2 x 2 splat map, all weight on the third layer (blue channel).
    assert!(world.set_texture(
        &gpu,
        5,
        &TextureData {
            width: 2,
            height: 2,
            rgba: [0u8, 0, 255, 0].repeat(4),
            filter: TextureFilter::Bilinear,
            wrap: TextureWrap::Clamp,
            mipmaps: false,
            anisotropy: 1,
            srgb: false,
        }
    ));
    let values = |layers: f32| {
        shader::pack(
            &props,
            &[
                ("sand".into(), [0.8, 0.7, 0.5, 1.0]),
                ("grass".into(), [0.1, 0.6, 0.1, 1.0]),
                ("rock".into(), [0.8, 0.05, 0.05, 1.0]),
                ("snow".into(), [0.9, 0.9, 0.95, 1.0]),
                ("levels".into(), [-5.0, 50.0, 0.0, 1.0]),
                ("detail".into(), [6.0, 0.0, 0.0, 0.0]),
                ("layers".into(), [layers, 0.0, 0.0, 0.0]),
                ("tiling".into(), [4.0, 4.0, 4.0, 4.0]),
            ],
        )
    };
    let floor = |material: u32| {
        let mut v = pool(false);
        v.meshes = vec![MeshInstance {
            mesh: primitive_id("plane").unwrap(),
            model: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0))
                * Mat4::from_scale(Vec3::splat(2.0)),
            color: [1.0; 4],
            material,
            ..Default::default()
        }];
        v
    };
    let centre = Vec3::new(0.0, -1.0, 0.0);
    world.set_material(&gpu, 8, 2, &values(0.0), [Some(5), None]);
    let banded = at(&render(&mut world, &gpu, floor(8)), centre);
    assert!(banded[1] > banded[0], "grass by the bands: {banded:?}");
    world.set_material(&gpu, 8, 2, &values(1.0), [Some(5), None]);
    let painted = at(&render(&mut world, &gpu, floor(8)), centre);
    assert!(
        painted[0] > painted[1] * 2,
        "the painted rock layer: {painted:?}"
    );
}
