// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Decals (M11-DCL): boxes that paint their image onto the meshes inside them.

use platypus_core::glam::{Mat4, Vec3};
use platypus_render::testing::{assert_golden, shared_gpu};
use platypus_render::{
    ALL_LAYERS, Color, Decal, Light, LightKind, MeshInstance, OffscreenTarget, RenderTarget,
    TextureData, TextureFilter, TextureWrap, WorldCamera, WorldRenderer, WorldView, primitive_id,
    wgpu,
};

const SIZE: (u32, u32) = (200, 150);

fn camera() -> WorldCamera {
    WorldCamera::perspective(
        platypus_core::glam::camera::rh::view::look_at_mat4(
            Vec3::new(0.0, 4.0, 3.0),
            Vec3::new(0.0, 0.0, -0.3),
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

/// A grey floor and a small block standing on it, lit from above.
fn scene(decals: Vec<Decal>) -> WorldView {
    let mut v = WorldView::new(camera(), [0.0, 0.0, 1.0, 1.0]);
    v.meshes = vec![
        MeshInstance {
            mesh: primitive_id("plane").unwrap(),
            color: [0.5, 0.5, 0.5, 1.0],
            ..Default::default()
        },
        MeshInstance {
            mesh: primitive_id("cube").unwrap(),
            model: Mat4::from_translation(Vec3::new(-1.0, 0.2, 0.2))
                * Mat4::from_scale(Vec3::splat(0.4)),
            color: [0.5, 0.5, 0.5, 1.0],
            ..Default::default()
        },
    ];
    v.lights = vec![Light {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: Vec3::ZERO,
        direction: Vec3::new(-0.2, -1.0, -0.3).normalize(),
        range: 0.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
    }];
    v.decals = decals;
    v
}

/// A decal lying on the floor at `at`, `w` by `h` metres, projecting straight down.
fn floor_decal(at: Vec3, w: f32, h: f32, color: [f32; 4], texture: Option<u32>) -> Decal {
    Decal {
        model: Mat4::from_translation(at)
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(w, h, 1.0)),
        color,
        texture,
        angle_fade: 70.0,
    }
}

/// The pixel a world point lands on.
fn pixel_of(p: Vec3) -> (u32, u32) {
    let c = camera().view_proj.project_point3(p);
    (
        ((c.x * 0.5 + 0.5) * SIZE.0 as f32) as u32,
        ((0.5 - c.y * 0.5) * SIZE.1 as f32) as u32,
    )
}

fn at(pixels: &[u8], p: Vec3) -> [u8; 4] {
    let (x, y) = pixel_of(p);
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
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

/// An image: blue on the left half, yellow on the right, a red bar along the top.
fn halves() -> TextureData {
    let (w, h) = (16u32, 16u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend(match (x < w / 2, y < 3) {
                (_, true) => [230, 20, 20, 255],
                (true, false) => [30, 60, 230, 255],
                (false, false) => [240, 210, 20, 255],
            });
        }
    }
    TextureData {
        width: w,
        height: h,
        rgba,
        filter: TextureFilter::Point,
        wrap: TextureWrap::Clamp,
        mipmaps: false,
        anisotropy: 1,
        srgb: true,
    }
}

// M11-DCL-02
#[test]
fn decals_paint_what_faces_them_inside_their_box_and_nothing_else() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    assert!(world.set_texture(&gpu, 7, &halves()));
    let plain = render(&mut world, &gpu, scene(Vec::new()));
    assert_eq!(world.decal_count(), 0);
    let red = [1.0, 0.08, 0.05, 1.0];
    let painted = render(
        &mut world,
        &gpu,
        scene(vec![
            // Over the block: its top takes it, its front (turned 90 degrees away) doesn't.
            floor_decal(Vec3::new(-1.0, 0.0, 0.0), 1.2, 1.2, red, None),
            floor_decal(Vec3::new(1.0, 0.0, -0.8), 1.2, 1.2, [1.0; 4], Some(7)),
        ]),
    );
    assert_eq!(world.decal_count(), 2);
    let reddish = |p: [u8; 4]| u16::from(p[0]) > 2 * u16::from(p[1]).max(10);
    // The floor in the box, and the block's top.
    assert!(
        reddish(at(&painted, Vec3::new(-1.3, 0.0, -0.4))),
        "floor {:?}",
        at(&painted, Vec3::new(-1.3, 0.0, -0.4))
    );
    assert!(
        reddish(at(&painted, Vec3::new(-1.0, 0.4, 0.15))),
        "block top"
    );
    assert!(!reddish(at(&plain, Vec3::new(-1.3, 0.0, -0.4))));
    // The block's front, and the floor outside the box, as they were.
    for p in [
        Vec3::new(-1.0, 0.15, 0.4),
        Vec3::new(-1.0, 0.0, 1.2),
        Vec3::new(0.2, 0.0, 0.0),
    ] {
        assert_eq!(at(&painted, p), at(&plain, p), "{p} changed");
    }
    // The image: blue on the left, yellow on the right, its top (red) away from the camera.
    let left = at(&painted, Vec3::new(0.75, 0.0, -0.7));
    let right = at(&painted, Vec3::new(1.25, 0.0, -0.7));
    let top = at(&painted, Vec3::new(1.0, 0.0, -1.35));
    assert!(left[2] > left[0] && left[2] > left[1], "left {left:?}");
    assert!(
        right[0] > right[2] && right[1] > right[2],
        "right {right:?}"
    );
    assert!(reddish(top), "top {top:?}");

    let mut sheet = plain.clone();
    sheet.extend_from_slice(&painted);
    assert_golden("M11-DCL-02", SIZE.0, SIZE.1 * 2, &sheet, 3);
}
