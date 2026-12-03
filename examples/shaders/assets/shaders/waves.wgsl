// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Waves: a flat grid lifted by two travelling waves in `vertex`, and its normal worked out from
// the same waves in `surface`, so the light catches the slopes.

struct Properties {
    deep: vec4<f32>,
    height: f32,
    length: f32,
    speed: f32,
};

fn wave(p: vec2<f32>) -> f32 {
    let k = 6.2831853 / props.length;
    let t = g.time.x * props.speed;
    return 0.6 * sin(p.x * k + t) + 0.4 * sin(dot(p, vec2<f32>(0.6, 0.8)) * k * 1.7 + t * 1.3);
}

fn vertex(v: VertexIn) -> vec3<f32> {
    return v.world + vec3<f32>(0.0, wave(v.world.xz) * props.height, 0.0);
}

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let e = 0.05;
    let dx = (wave(in.world.xz + vec2<f32>(e, 0.0)) - wave(in.world.xz - vec2<f32>(e, 0.0))) / (2.0 * e);
    let dz = (wave(in.world.xz + vec2<f32>(0.0, e)) - wave(in.world.xz - vec2<f32>(0.0, e))) / (2.0 * e);
    o.normal = normalize(vec3<f32>(-dx * props.height, 1.0, -dz * props.height));
    o.albedo = props.deep.rgb;
    o.smoothness = 0.9;
    return o;
}
