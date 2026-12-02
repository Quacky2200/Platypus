// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Screen-space ambient occlusion in three passes. The first finds how much of the hemisphere over
// each point the geometry nearby hides: twelve samples in a disc `radius` metres wide, turned per
// pixel, their positions rebuilt from depth (`view_pos`), each counting by how far above the
// surface it is (the cosine) and fading out with distance. It keeps the result in the picture's
// alpha. The second and third blur it along x and then y, weighted by depth so edges stay sharp,
// and the third darkens the picture by it. Runs on the HDR picture by default, before bloom and
// tonemapping. The picture's alpha comes out 1.

const AO_SAMPLES: i32 = 12;

// The surface normal at `uv` (at `p`), from the neighbours on the nearer side of each axis.
fn ao_normal(uv: vec2<f32>, p: vec3<f32>) -> vec3<f32> {
    let px = pixel();
    let right = view_pos(uv + vec2<f32>(px.x, 0.0)) - p;
    let left = p - view_pos(uv - vec2<f32>(px.x, 0.0));
    let up = view_pos(uv - vec2<f32>(0.0, px.y)) - p;
    let down = p - view_pos(uv + vec2<f32>(0.0, px.y));
    let dx = select(right, left, abs(left.z) < abs(right.z));
    let dy = select(up, down, abs(down.z) < abs(up.z));
    var n = normalize(cross(dx, dy));
    // Facing the camera.
    if (dot(n, p) > 0.0) {
        n = -n;
    }
    return n;
}

// How open the point at `uv` is: 1 in the open, less in creases and under things.
fn ao_openness(uv: vec2<f32>) -> f32 {
    let d = scene_depth(uv);
    if (d > 1.0e5) {
        return 1.0;
    }
    let p = view_pos(uv);
    let n = ao_normal(uv, p);
    let r = max(radius, 0.01);
    let disc = metres_to_uv(r, d);
    // A fixed turn per pixel (not per frame: it would shimmer); the blur smooths the pattern.
    let turn = hash21(floor(uv * fx.size.xy)) * 6.2831853;
    var hidden = 0.0;
    for (var i = 0; i < AO_SAMPLES; i++) {
        let t = (f32(i) + 0.5) / f32(AO_SAMPLES);
        // A golden-angle spiral, denser near the middle.
        let a = turn + f32(i) * 2.3999632;
        let s = view_pos(uv + vec2<f32>(cos(a), sin(a)) * t * disc);
        let v = s - p;
        let vv = dot(v, v);
        let near = clamp(1.0 - vv / (r * r), 0.0, 1.0);
        hidden += max(dot(v * inverseSqrt(vv + 1e-8), n) - bias, 0.0) * near;
    }
    let open = clamp(1.0 - intensity * hidden / f32(AO_SAMPLES) * 2.0, 0.0, 1.0);
    return pow(open, max(power, 0.01));
}

// The openness kept in alpha, blurred along `dir` with weights that drop across depth edges.
fn ao_blurred(uv: vec2<f32>, dir: vec2<f32>) -> f32 {
    let d0 = scene_depth(uv);
    var sum = 0.0;
    var total = 0.0;
    for (var i = -4; i <= 4; i++) {
        let at = uv + dir * pixel() * f32(i);
        let d = scene_depth(at);
        let w = exp(-f32(i * i) / 8.0) * exp(-abs(d - d0) / (0.02 * d0 + 0.01));
        sum += scene(at).a * w;
        total += w;
    }
    return sum / max(total, 1e-6);
}

fn effect(uv: vec2<f32>, color: vec4<f32>) -> vec4<f32> {
    let step = pass_index();
    if (step == 0u) {
        return vec4<f32>(color.rgb, ao_openness(uv));
    }
    if (step == 1u) {
        return vec4<f32>(color.rgb, ao_blurred(uv, vec2<f32>(1.0, 0.0)));
    }
    return vec4<f32>(color.rgb * ao_blurred(uv, vec2<f32>(0.0, 1.0)), 1.0);
}
