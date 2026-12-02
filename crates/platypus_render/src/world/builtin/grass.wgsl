// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Grass (`builtin:grass`, made by `Grass.create`): blades in merged meshes, swaying in the wind and
// thinning out with distance. A blade's texture coordinate v says how far up it a vertex is (0 at
// the root, 1 at the tip), so the wind bends tips and leaves roots; gusts roll across the field.
// The colour runs from `root` to `tip`; past `fade.x` metres blades are dropped by a dither until
// none are left at `fade.y` (the material is cut-out). Lit with a normal leaning up, as a lawn
// reads from a distance.

struct Properties {
    root: vec4<f32>,
    tip: vec4<f32>,
    // x: how far tips move (metres), y: how fast they sway, z: the wind's direction (radians about
    // y), w: how strong the gusts are (0 to 1).
    wind: vec4<f32>,
    // x: where blades start thinning out, y: where none are left (metres from the camera).
    fade: vec4<f32>,
};

fn grass_hash(p: vec2<f32>) -> f32 {
    var h = bitcast<u32>(p.x) * 747796405u + bitcast<u32>(p.y) * 2891336453u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h >> 8u) / 16777216.0;
}

fn grass_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(grass_hash(i), grass_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(grass_hash(i + vec2<f32>(0.0, 1.0)), grass_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

// How far up its blade a vertex is, from its texture coordinate (the mesh's v, bottom-up).
fn grass_height(uv: vec2<f32>) -> f32 {
    return clamp(1.0 - uv.y, 0.0, 1.0);
}

fn vertex(v: VertexIn) -> vec3<f32> {
    let h = grass_height(v.uv);
    let dir = vec2<f32>(cos(props.wind.z), sin(props.wind.z));
    let t = g.time.x * props.wind.y;
    // A gust is a soft blob of noise blown along the wind.
    let gust = grass_noise(v.world.xz * 0.08 - dir * t * 0.6) * props.wind.w;
    let sway = sin(t * 2.3 + dot(v.world.xz, dir) * 0.7 + grass_hash(floor(v.world.xz * 3.0)) * 6.28) * 0.35;
    let bend = (sway + 0.4 + gust * 1.5) * props.wind.x * h * h;
    // Bent over, the tip also drops a little.
    return v.world + vec3<f32>(dir.x * bend, -abs(bend) * 0.3 * h, dir.y * bend);
}

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let h = grass_height(in.uv);
    o.albedo = mix(props.root.rgb, props.tip.rgb, h) * (0.85 + grass_hash(floor(in.world.xz * 2.0)) * 0.3);
    o.normal = normalize(mix(in.normal, vec3<f32>(0.0, 1.0, 0.0), 0.65));
    o.metallic = 0.0;
    o.smoothness = 0.15;
    o.specular = vec4<f32>(0.0);
    // Thinning out with distance: a stable dither (by place, not frame) against the fade.
    let d = length(in.world - g.camera.xyz);
    let keep = 1.0 - smoothstep(props.fade.x, max(props.fade.y, props.fade.x + 0.01), d);
    let n = grass_hash(floor(in.world.xz * 4.0) + vec2<f32>(0.5, 0.5));
    o.alpha = select(0.0, 1.0, n < keep);
    return o;
}
