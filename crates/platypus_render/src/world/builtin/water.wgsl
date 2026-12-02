// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Water (`builtin:water`, made by `Water.create`): a grid lifted by four Gerstner waves in
// `vertex` (crests sharpen and lean as `choppiness` rises), its normal from the same waves in
// `surface`, its colour deep looking down and lighter at grazing angles and on the crests, foam on
// the highest crests, see-through by `opacity`. The sun's highlight and the sky's reflection are the
// engine's lighting. The script's `Water.heightAt` runs the same sum, so things float on it.

struct Properties {
    // The colour looking straight down, and at grazing angles and on crests.
    deep: vec4<f32>,
    shallow: vec4<f32>,
    // rgb: foam; a: how much.
    foam: vec4<f32>,
    // x: height (metres, crest to trough of the biggest wave / 2), y: length (metres), z: speed
    // (1: as deep water's waves travel), w: the direction they travel (radians about y).
    waves: vec4<f32>,
    // x: smoothness, y: opacity, z: choppiness (0 round, 1 sharp crests).
    look: vec4<f32>,
};

struct WaterPoint {
    // How far the surface moved (x, y, z).
    offset: vec3<f32>,
    // Its normal.
    normal: vec3<f32>,
};

fn water_at(p: vec2<f32>) -> WaterPoint {
    // Each wave's turn from the main direction, length and height (as `Water.heightAt` has them).
    var turns = array<f32, 4>(0.0, 0.6, -0.9, 1.7);
    var lengths = array<f32, 4>(1.0, 0.61, 0.37, 0.23);
    var heights = array<f32, 4>(0.5, 0.28, 0.14, 0.08);
    var offset = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    let t = g.time.x;
    for (var i = 0; i < 4; i++) {
        let angle = props.waves.w + turns[i];
        let d = vec2<f32>(cos(angle), sin(angle));
        let wl = max(props.waves.y * lengths[i], 0.05);
        let a = props.waves.x * heights[i];
        let k = 6.2831853 / wl;
        let c = sqrt(9.81 / k) * props.waves.z;
        let phase = k * (dot(d, p) - c * t);
        // Steepness spread over the waves so crests don't loop.
        let q = clamp(props.look.z, 0.0, 1.0) / max(k * a * 4.0, 1e-4);
        let cp = cos(phase);
        let sp = sin(phase);
        offset += vec3<f32>(q * a * d.x * cp, a * sp, q * a * d.y * cp);
        n -= vec3<f32>(d.x * k * a * cp, q * k * a * sp, d.y * k * a * cp);
    }
    return WaterPoint(offset, normalize(n));
}

fn vertex(v: VertexIn) -> vec3<f32> {
    return v.world + water_at(v.world.xz).offset;
}

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let w = water_at(in.world.xz);
    var n = w.normal;
    if (!in.front) {
        n = -n;
    }
    let v = normalize(g.camera.xyz - in.world);
    let facing = clamp(dot(n, v), 0.0, 1.0);
    let fresnel = pow(1.0 - facing, 4.0);
    // How high this point is among the waves, 0 at the troughs to 1 at the crests.
    let crest = clamp(w.offset.y / max(props.waves.x, 1e-4) * 0.5 + 0.5, 0.0, 1.0);
    var color = mix(props.deep.rgb, props.shallow.rgb, clamp(fresnel * 0.8 + crest * 0.35, 0.0, 1.0));
    let foam = smoothstep(0.78, 1.0, crest) * props.foam.a;
    color = mix(color, props.foam.rgb, foam);
    o.albedo = color;
    o.normal = n;
    o.metallic = 0.0;
    o.smoothness = mix(props.look.x, 0.4, foam);
    o.occlusion = 1.0;
    o.emission = vec3<f32>(0.0);
    o.specular = vec4<f32>(0.0);
    // Clearer looking down, more solid at grazing angles and in foam.
    o.alpha = clamp(mix(props.look.y, 1.0, max(fresnel, foam)), 0.0, 1.0);
    return o;
}
