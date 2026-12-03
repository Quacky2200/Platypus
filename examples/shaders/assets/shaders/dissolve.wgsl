// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Dissolve: the surface is cut away where a 3D noise lies under a threshold that rises and falls,
// with a glowing rim along the cut. The material is a cut-out, so the holes reach its shadow too.

struct Properties {
    edge: vec4<f32>,
    speed: f32,
    scale: f32,
};

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
}

// Smooth value noise, 0 to 1.
fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let threshold = 0.5 + 0.45 * sin(g.time.x * props.speed - 1.2);
    let n = noise3(in.world * props.scale) * 0.7 + noise3(in.world * props.scale * 2.7) * 0.3;
    // A cut-out with the default cut-off of 0.5: shown where the noise is above the threshold.
    o.alpha = n - threshold + 0.5;
    let rim = 1.0 - smoothstep(0.0, 0.06, n - threshold);
    o.emission += props.edge.rgb * rim * 6.0;
    return o;
}
