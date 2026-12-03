// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Stripes: two colours in diagonal bands across the world, whatever the mesh's UVs.

struct Properties {
    a: vec4<f32>,
    b: vec4<f32>,
    width: f32,
};

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let band = step(0.5, fract((in.world.x + in.world.y) / props.width));
    o.albedo = mix(props.a.rgb, props.b.rgb, band);
    return o;
}
