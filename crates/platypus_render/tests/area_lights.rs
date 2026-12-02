// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Area lights (M11-AREA): glowing rectangles that light what is in front of them.

use platypus_core::glam::{Mat4, Vec3};
use platypus_render::testing::{assert_golden, shared_gpu};
use platypus_render::{
    ALL_LAYERS, Color, Light, LightKind, MeshInstance, OffscreenTarget, RenderTarget, WorldCamera,
    WorldRenderer, WorldView, primitive_id, wgpu,
};

const SIZE: (u32, u32) = (200, 150);

fn camera() -> WorldCamera {
    WorldCamera::perspective(
        platypus_core::glam::camera::rh::view::look_at_mat4(
            Vec3::new(0.0, 6.0, 4.0),
            Vec3::new(0.0, 0.0, 0.0),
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

/// A dark floor, a slab held above the light (its top faces away from it), and `light`.
fn scene(light: Option<Light>) -> WorldView {
    let mut v = WorldView::new(camera(), [0.0, 0.0, 1.0, 1.0]);
    v.meshes = vec![
        MeshInstance {
            mesh: primitive_id("plane").unwrap(),
            color: [0.5, 0.5, 0.5, 1.0],
            smoothness: 0.2,
            ..Default::default()
        },
        MeshInstance {
            mesh: primitive_id("cube").unwrap(),
            model: Mat4::from_translation(Vec3::new(2.5, 2.6, 0.0))
                * Mat4::from_scale(Vec3::new(1.0, 0.2, 1.0)),
            color: [0.5, 0.5, 0.5, 1.0],
            ..Default::default()
        },
    ];
    v.lights = light.into_iter().collect();
    v
}

/// A panel 3 m long (along x) and 0.4 m wide, 1.5 m up, facing down.
fn panel() -> Light {
    Light {
        kind: LightKind::Area {
            width: 3.0,
            height: 0.4,
            right: Vec3::X,
        },
        color: [3.0, 3.0, 3.0],
        position: Vec3::new(0.0, 1.5, 0.0),
        direction: Vec3::NEG_Y,
        range: 15.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie: None,
    }
}

fn pixel_of(p: Vec3) -> (u32, u32) {
    let c = camera().view_proj.project_point3(p);
    (
        ((c.x * 0.5 + 0.5) * SIZE.0 as f32) as u32,
        ((0.5 - c.y * 0.5) * SIZE.1 as f32) as u32,
    )
}

fn luma_at(pixels: &[u8], p: Vec3) -> f32 {
    let (x, y) = pixel_of(p);
    let i = ((y * SIZE.0 + x) * 4) as usize;
    0.2126 * f32::from(pixels[i])
        + 0.7152 * f32::from(pixels[i + 1])
        + 0.0722 * f32::from(pixels[i + 2])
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

// M11-AREA-01
#[test]
fn an_area_light_lights_along_its_length_and_only_in_front() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    let dark = render(&mut world, &gpu, scene(None));
    let lit = render(&mut world, &gpu, scene(Some(panel())));
    let base = luma_at(&dark, Vec3::ZERO);
    let under = luma_at(&lit, Vec3::ZERO);
    assert!(under > base + 40.0, "lit under it: {under} over {base}");
    // As far out along its length as across it, the floor is brighter along it.
    let along = luma_at(&lit, Vec3::new(1.6, 0.0, 0.0));
    let across = luma_at(&lit, Vec3::new(0.0, 0.0, 1.6));
    assert!(
        along > across + 10.0,
        "longer one way: {along} along, {across} across"
    );
    // The slab's top, above the panel's plane, gets none of its light.
    let top = Vec3::new(2.5, 2.7, 0.0);
    assert!(
        (luma_at(&lit, top) - luma_at(&dark, top)).abs() < 3.0,
        "behind it: {} vs {}",
        luma_at(&lit, top),
        luma_at(&dark, top)
    );
    assert_golden("M11-AREA-01", SIZE.0, SIZE.1, &lit, 3);
}
