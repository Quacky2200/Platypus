// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Decals (M11-DCL): boxes that paint their image onto the meshes inside them.

use platypus_core::glam::{Mat4, Vec3};
use platypus_render::testing::{assert_golden, shared_gpu};
use platypus_render::{
    ALL_LAYERS, Color, Decal, Light, LightCookie, LightKind, MeshInstance, OffscreenTarget,
    RenderTarget, TextureData, TextureFilter, TextureWrap, WorldCamera, WorldRenderer, WorldView,
    primitive_id, wgpu,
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
        cookie: None,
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
        ..Default::default()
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

/// An image: white on the left half, black on the right.
fn half_white() -> TextureData {
    let (w, h) = (16u32, 16u32);
    let rgba = (0..w * h)
        .flat_map(|i| {
            if i % w < w / 2 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        })
        .collect();
    TextureData { rgba, ..halves() }
}

/// The floor and block lit by one light alone.
fn lit_by(light: Light) -> WorldView {
    let mut v = scene(Vec::new());
    v.lights = vec![light];
    v
}

fn luma(p: [u8; 4]) -> f32 {
    0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])
}

// M11-COOKIE-01
#[test]
fn a_cookie_lets_light_through_its_image_only() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    assert!(world.set_texture(&gpu, 9, &half_white()));
    // A spot light straight down over (1, 0, 0) through an image half white, half black: one
    // side of the pool of light is lit, the other is not.
    let spot = |color: f32, cookie: Option<LightCookie>| Light {
        kind: LightKind::Spot {
            inner_degrees: 60.0,
            outer_degrees: 70.0,
        },
        color: [color; 3],
        position: Vec3::new(1.0, 3.0, 0.0),
        direction: Vec3::NEG_Y,
        range: 20.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie,
    };
    let cookie = Some(LightCookie {
        texture: 9,
        size: 1.0,
        ..Default::default()
    });
    // What the floor is without the light (the ambient light alone).
    let unlit = render(&mut world, &gpu, lit_by(spot(0.0, None)));
    let open = render(&mut world, &gpu, lit_by(spot(4.0, None)));
    let cut = render(&mut world, &gpu, lit_by(spot(4.0, cookie)));
    let (a, b) = (Vec3::new(0.5, 0.0, 0.0), Vec3::new(1.5, 0.0, 0.0));
    let base = luma(at(&unlit, a)).max(luma(at(&unlit, b)));
    let (open_a, open_b) = (luma(at(&open, a)), luma(at(&open, b)));
    let (cut_a, cut_b) = (luma(at(&cut, a)), luma(at(&cut, b)));
    assert!(
        open_a > base + 40.0 && open_a < 250.0,
        "lit, not burnt out: {open_a} over {base}"
    );
    assert!(
        (open_a - open_b).abs() < 15.0,
        "even without a cookie: {open_a} {open_b}"
    );
    // One side keeps its light, the other is back to the ambient light.
    let (bright, dark) = if cut_a > cut_b {
        (cut_a, cut_b)
    } else {
        (cut_b, cut_a)
    };
    assert!(
        bright > open_a.min(open_b) - 10.0,
        "the white half lets it through: {bright}"
    );
    assert!(
        dark < base + 10.0,
        "the black half stops it: {dark} (ambient {base}, lit {bright})"
    );

    // A directional light's cookie repeats: 1 m stripes of light and dark across the floor.
    let sun = Light {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: Vec3::ZERO,
        direction: Vec3::NEG_Y,
        range: 0.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie: Some(LightCookie {
            texture: 9,
            size: 1.0,
            ..Default::default()
        }),
    };
    let striped = render(&mut world, &gpu, lit_by(sun));
    let samples: Vec<f32> = (0..8)
        .map(|i| {
            luma(at(
                &striped,
                Vec3::new(-1.0 + i as f32 * 0.25 + 0.125, 0.0, 1.0),
            ))
        })
        .collect();
    let (hi, lo) = samples
        .iter()
        .fold((0.0f32, 255.0f32), |(h, l), &s| (h.max(s), l.min(s)));
    assert!(hi > lo + 40.0, "stripes: {samples:?}");
    // Two repeats over two metres: the pattern comes back after one.
    assert!(
        (samples[0] - samples[4]).abs() < 12.0,
        "repeats every metre: {samples:?}"
    );

    let mut sheet = cut.clone();
    sheet.extend_from_slice(&striped);
    assert_golden("M11-COOKIE-01", SIZE.0, SIZE.1 * 2, &sheet, 3);
}

/// A flat normal map tilted towards +x (linear, a normal of (0.8, 0, 0.6)).
fn tilted_normals() -> TextureData {
    TextureData {
        rgba: [229u8, 128, 204, 255].repeat(16 * 16),
        srgb: false,
        ..halves()
    }
}

/// Lit from straight above, so a tilted normal is darker.
fn from_above(decals: Vec<Decal>) -> WorldView {
    let mut v = scene(decals);
    v.lights[0].direction = Vec3::NEG_Y;
    v
}

fn colour_of(p: [u8; 4]) -> [f32; 3] {
    let sum = (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).max(1.0);
    [
        f32::from(p[0]) / sum,
        f32::from(p[1]) / sum,
        f32::from(p[2]) / sum,
    ]
}

// M11-DCL-08
#[test]
fn normal_decals_bend_the_light_priorities_stack_and_many_decals_tile() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    assert!(world.set_texture(&gpu, 11, &tilted_normals()));
    let plain = render(&mut world, &gpu, from_above(Vec::new()));
    // A dent: only its normal map (no paint), over the floor at (1, 0, 0).
    let dent = Decal {
        normal_texture: Some(11),
        paint_color: false,
        ..floor_decal(Vec3::new(1.0, 0.0, 0.0), 1.0, 1.0, [1.0; 4], None)
    };
    let dented = render(&mut world, &gpu, from_above(vec![dent]));
    let inside = Vec3::new(1.0, 0.0, 0.0);
    let (lit, bent) = (luma(at(&plain, inside)), luma(at(&dented, inside)));
    assert!(
        bent < lit - 8.0,
        "the tilted normal takes less light: {bent} vs {lit}"
    );
    let (a, b) = (
        colour_of(at(&plain, inside)),
        colour_of(at(&dented, inside)),
    );
    assert!(
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.03),
        "no paint: {a:?} vs {b:?}"
    );
    let outside = Vec3::new(0.2, 0.0, 0.0);
    assert_eq!(at(&dented, outside), at(&plain, outside));

    // Two overlapping decals: the higher priority on top whichever comes first in the list.
    let red = [1.0, 0.05, 0.05, 1.0];
    let blue = [0.05, 0.05, 1.0, 1.0];
    let mut on_top = |list: Vec<Decal>| {
        let p = render(&mut world, &gpu, from_above(list));
        at(&p, Vec3::new(1.0, 0.0, -0.3))
    };
    let decal = |color: [f32; 4], priority: i32| Decal {
        priority,
        ..floor_decal(Vec3::new(1.0, 0.0, -0.3), 0.8, 0.8, color, None)
    };
    for list in [
        vec![decal(red, 1), decal(blue, 0)],
        vec![decal(blue, 0), decal(red, 1)],
    ] {
        let p = on_top(list);
        assert!(p[0] > p[2] * 2, "red on top: {p:?}");
    }

    // Twenty decals (past the tiling threshold), nineteen far off: the near one still paints, and
    // the picture matches the one decal alone (untiled).
    let alone = render(&mut world, &gpu, from_above(vec![decal(red, 0)]));
    let mut many: Vec<Decal> = (0..19)
        .map(|i| floor_decal(Vec3::new(40.0 + i as f32, 0.0, -30.0), 0.5, 0.5, blue, None))
        .collect();
    many.push(decal(red, 0));
    let tiled = render(&mut world, &gpu, from_above(many));
    assert_eq!(world.decal_count(), 20);
    for p in [
        Vec3::new(1.0, 0.0, -0.3),
        Vec3::new(0.2, 0.0, 0.0),
        Vec3::new(-1.3, 0.0, -0.4),
    ] {
        let (x, y) = (at(&tiled, p), at(&alone, p));
        assert!(
            x.iter().zip(&y).all(|(a, b)| a.abs_diff(*b) <= 2),
            "{p}: tiled {x:?} vs {y:?}"
        );
    }
}

/// A cube cookie, three faces across and two down: the down face (-up, the first of the second
/// row) black, the rest white.
fn cube_dark_below() -> TextureData {
    let (w, h) = (48u32, 32u32);
    let rgba = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            if x < 16 && y >= 16 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        })
        .collect();
    TextureData {
        width: w,
        height: h,
        rgba,
        ..halves()
    }
}

// M11-COOKIE-02
#[test]
fn a_point_lights_cube_cookie_and_a_scrolling_sun_cookie() {
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    assert!(world.set_texture(&gpu, 21, &cube_dark_below()));
    assert!(world.set_texture(&gpu, 9, &half_white()));
    // A point light 2 m over (1, 0, 0) facing -z (its frame: right +x, up +y): straight below is
    // its down face (black), far to the side its right face (white).
    let point = |cookie: Option<LightCookie>| Light {
        kind: LightKind::Point,
        color: [6.0; 3],
        position: Vec3::new(1.0, 2.0, 0.0),
        direction: Vec3::NEG_Z,
        range: 20.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie,
    };
    let cube = Some(LightCookie {
        texture: 21,
        ..Default::default()
    });
    let open = render(&mut world, &gpu, lit_by(point(None)));
    let cut = render(&mut world, &gpu, lit_by(point(cube)));
    let unlit = render(
        &mut world,
        &gpu,
        lit_by(Light {
            color: [0.0; 3],
            ..point(None)
        }),
    );
    let below = Vec3::new(1.0, 0.0, 0.3);
    let side = Vec3::new(-1.6, 0.0, 0.5);
    assert!(
        luma(at(&cut, below)) < luma(at(&unlit, below)) + 8.0,
        "dark under it: {} (unlit {}, open {})",
        luma(at(&cut, below)),
        luma(at(&unlit, below)),
        luma(at(&open, below))
    );
    assert!(luma(at(&open, below)) > luma(at(&unlit, below)) + 30.0);
    assert!(
        (luma(at(&cut, side)) - luma(at(&open, side))).abs() < 8.0,
        "lit to the side as without it: {} vs {}",
        luma(at(&cut, side)),
        luma(at(&open, side))
    );
    // A sun's cookie of 1 m stripes sliding 0.5 m a second along x: half a second in, the
    // stripes have moved half their repeat (light where dark was).
    let sun = Light {
        kind: LightKind::Directional,
        color: [1.0; 3],
        position: Vec3::ZERO,
        direction: Vec3::NEG_Y,
        range: 0.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie: Some(LightCookie {
            texture: 9,
            size: 1.0,
            scroll: [0.5, 0.0],
        }),
    };
    world.time = 0.0;
    let still = render(&mut world, &gpu, lit_by(sun));
    world.time = 1.0;
    let moved = render(&mut world, &gpu, lit_by(sun));
    let p = Vec3::new(-0.75, 0.0, 1.0);
    let q = Vec3::new(-0.25, 0.0, 1.0);
    assert!(
        (luma(at(&moved, p)) - luma(at(&still, q))).abs() < 10.0
            && (luma(at(&moved, q)) - luma(at(&still, p))).abs() < 10.0,
        "moved by half a repeat: {} {} / {} {}",
        luma(at(&still, p)),
        luma(at(&still, q)),
        luma(at(&moved, p)),
        luma(at(&moved, q))
    );
    assert!(
        (luma(at(&still, p)) - luma(at(&still, q))).abs() > 30.0,
        "stripes"
    );
    world.time = 0.0;
}

// M11-COOKIE-03
#[test]
fn a_cookie_shapes_the_light_shafts_in_fog() {
    use platypus_render::{Fog, FogMode, VolumetricFog};
    let gpu = shared_gpu();
    let mut world = WorldRenderer::new(&gpu);
    assert!(world.set_texture(&gpu, 9, &half_white()));
    // A spot light straight down through fog, seen from the side: its beam's two halves.
    let spot = |cookie: Option<LightCookie>| Light {
        kind: LightKind::Spot {
            inner_degrees: 40.0,
            outer_degrees: 50.0,
        },
        color: [8.0; 3],
        position: Vec3::new(0.0, 3.0, -0.5),
        direction: Vec3::NEG_Y,
        range: 20.0,
        shadows: None,
        culling_mask: ALL_LAYERS,
        volumetric: 1.0,
        cookie,
    };
    let foggy = |light: Light| {
        let mut v = lit_by(light);
        v.meshes.truncate(1);
        v.fog = Some(Fog {
            mode: FogMode::Exponential,
            color: [0.02, 0.02, 0.02],
            density: 0.15,
            volumetric: Some(VolumetricFog {
                intensity: 1.0,
                distance: 20.0,
                ..Default::default()
            }),
            ..Default::default()
        });
        v
    };
    let open = render(&mut world, &gpu, foggy(spot(None)));
    let cut = render(
        &mut world,
        &gpu,
        foggy(spot(Some(LightCookie {
            texture: 9,
            ..Default::default()
        }))),
    );
    // In the air inside the beam, 1.5 m up, on its two sides along the image's x.
    let (a, b) = (Vec3::new(-0.35, 1.5, -0.5), Vec3::new(0.35, 1.5, -0.5));
    let (oa, ob) = (luma(at(&open, a)), luma(at(&open, b)));
    let (ca, cb) = (luma(at(&cut, a)), luma(at(&cut, b)));
    assert!((oa - ob).abs() < 10.0, "an even beam without it: {oa} {ob}");
    assert!(
        (ca - cb).abs() > 15.0,
        "one half of the shaft dark with it: {ca} {cb} (open {oa} {ob})"
    );
}
