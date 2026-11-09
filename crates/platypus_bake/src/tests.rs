// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Two triangles for the quad a-b-c-d (counter-clockwise from the front).
fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3, albedo: [f32; 3]) -> Vec<Tri> {
    let t = |p| Tri {
        p,
        albedo,
        emission: [0.0; 3],
    };
    vec![t([a, b, c]), t([a, c, d])]
}

fn settings(min: Vec3, max: Vec3) -> Settings {
    Settings {
        min,
        max,
        spacing: 1.0,
        samples: 48,
        bounces: 1,
        sky: [0.0; 3],
        threads: 2,
    }
}

fn run(tris: Vec<Tri>, lights: &[BakeLight], s: &Settings) -> Baked {
    bake(tris, lights, s, &|_| {}).expect("a valid box")
}

fn at(b: &Baked, x: u32, y: u32, z: u32, face: usize) -> Vec3 {
    Vec3::from(b.faces[b.index(x, y, z) + face])
}

// M7-BAKE-01
#[test]
fn an_empty_scene_under_a_sky_is_that_sky_everywhere() {
    let mut s = settings(Vec3::ZERO, Vec3::splat(2.0));
    s.sky = [0.2, 0.3, 0.4];
    let b = run(Vec::new(), &[], &s);
    assert_eq!(b.dims, [3, 3, 3]);
    for p in b.faces.chunks(1) {
        assert!((Vec3::from(p[0]) - Vec3::new(0.2, 0.3, 0.4)).length() < 1e-4);
    }
    // Any normal reads the same sky through the cube's weights.
    let v = b.sample(Vec3::splat(0.7), Vec3::new(1.0, 2.0, -2.0).normalize());
    assert!((v - Vec3::new(0.2, 0.3, 0.4)).length() < 1e-4, "{v}");
}

// M7-BAKE-02
#[test]
fn a_baked_point_light_lights_open_ground_and_leaves_shadow_under_a_plate() {
    let light = BakeLight {
        kind: BakeKind::Point {
            position: Vec3::new(0.0, 3.0, 0.0),
            range: 30.0,
        },
        color: [100.0; 3],
    };
    // A black plate at y = 1.5, 4 m across, between the light and the probes below it.
    let h = 2.0;
    let plate = quad(
        Vec3::new(-h, 1.5, h),
        Vec3::new(h, 1.5, h),
        Vec3::new(h, 1.5, -h),
        Vec3::new(-h, 1.5, -h),
        [0.0; 3],
    );
    let s = settings(Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
    let b = run(plate, &[light], &s);
    // The +y face sees the light from open ground (x = 5) and not from under the plate.
    let open = at(&b, 11, 0, 0, 2);
    let under = at(&b, 6, 0, 0, 2);
    // 100 * (3 / 5.83) / (1 + 5.83^2), about 1.46.
    assert!((open.x - 1.46).abs() < 0.1, "lit: {open}");
    assert!(under.x < 0.01, "in shadow: {under}");
    // A face turned away from the light stays dark.
    assert!(at(&b, 11, 0, 0, 3).x < 0.01);
}

// M7-BAKE-03
#[test]
fn light_bounces_off_a_red_wall_and_is_gone_without_bounces() {
    let wall = quad(
        Vec3::new(1.0, -50.0, 50.0),
        Vec3::new(1.0, -50.0, -50.0),
        Vec3::new(1.0, 50.0, -50.0),
        Vec3::new(1.0, 50.0, 50.0),
        [1.0, 0.0, 0.0],
    );
    let mut s = settings(Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.5, 0.5, 0.5));
    s.sky = [1.0; 3];
    // The wall faces -x (counter-clockwise seen from -x), towards the probe.
    s.bounces = 1;
    let with = run(wall.clone(), &[], &s);
    let toward = at(&with, 0, 0, 0, 0);
    let away = at(&with, 0, 0, 0, 1);
    assert!(toward.x > 0.9 && toward.y < 0.05, "red wall: {toward}");
    assert!(
        (away - Vec3::ONE).length() < 0.05,
        "open sky behind: {away}"
    );
    s.bounces = 0;
    let without = run(wall, &[], &s);
    assert!(at(&without, 0, 0, 0, 0).length() < 0.05);
}

// M7-BAKE-04
#[test]
fn probes_inside_a_solid_take_the_air_round_them() {
    // A closed box, outward normals, 1.2 m half size.
    let h = 1.2;
    let c = |x, y, z| Vec3::new(x, y, z) * h;
    let black = [0.0; 3];
    let mut tris = Vec::new();
    for (a, b, cc, d) in [
        (
            c(1., -1., 1.),
            c(1., -1., -1.),
            c(1., 1., -1.),
            c(1., 1., 1.),
        ),
        (
            c(-1., -1., -1.),
            c(-1., -1., 1.),
            c(-1., 1., 1.),
            c(-1., 1., -1.),
        ),
        (
            c(-1., 1., 1.),
            c(1., 1., 1.),
            c(1., 1., -1.),
            c(-1., 1., -1.),
        ),
        (
            c(-1., -1., -1.),
            c(1., -1., -1.),
            c(1., -1., 1.),
            c(-1., -1., 1.),
        ),
        (
            c(-1., -1., 1.),
            c(1., -1., 1.),
            c(1., 1., 1.),
            c(-1., 1., 1.),
        ),
        (
            c(1., -1., -1.),
            c(-1., -1., -1.),
            c(-1., 1., -1.),
            c(1., 1., -1.),
        ),
    ] {
        tris.extend(quad(a, b, cc, d, black));
    }
    let mut s = settings(Vec3::splat(-3.0), Vec3::splat(3.0));
    s.sky = [1.0; 3];
    let b = run(tris, &[], &s);
    let middle = at(&b, 3, 3, 3, 2);
    assert!(
        middle.x.is_finite() && middle.x > 0.2,
        "filled from outside: {middle}"
    );
}

// M7-BAKE-05
#[test]
fn sampling_blends_probes_and_clamps_outside_the_grid() {
    let mut faces = vec![[0.0; 3]; 2 * 6];
    // The first probe's +x face is 1, the second's is 3.
    faces[0] = [1.0; 3];
    faces[6] = [3.0; 3];
    let b = Baked {
        min: Vec3::ZERO,
        spacing: 2.0,
        dims: [2, 1, 1],
        faces,
    };
    assert_eq!(b.sample(Vec3::ZERO, Vec3::X), Vec3::ONE);
    assert_eq!(
        b.sample(Vec3::new(1.0, 0.0, 0.0), Vec3::X),
        Vec3::splat(2.0)
    );
    assert_eq!(
        b.sample(Vec3::new(99.0, 5.0, 0.0), Vec3::X),
        Vec3::splat(3.0)
    );
    assert_eq!(b.max(), Vec3::new(2.0, 0.0, 0.0));
}

// M7-BAKE-06
#[test]
fn a_bad_box_or_too_many_probes_is_refused() {
    let mut s = settings(Vec3::ZERO, Vec3::ZERO);
    assert_eq!(bake(Vec::new(), &[], &s, &|_| {}), Err(BakeError::BadBox));
    s = settings(Vec3::ZERO, Vec3::splat(1000.0));
    s.spacing = 1.0;
    assert!(matches!(
        bake(Vec::new(), &[], &s, &|_| {}),
        Err(BakeError::TooManyProbes(_))
    ));
}
