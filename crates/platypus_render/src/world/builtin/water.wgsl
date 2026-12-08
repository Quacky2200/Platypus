// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Water (`builtin:water`, made by `Water.create`): a grid lifted by four Gerstner waves in
// `vertex` (crests sharpen and lean as `choppiness` rises), its normal from the same waves in
// `surface`, its colour deep looking down and lighter at grazing angles and on the crests, foam on
// the highest crests, see-through by `opacity`. The sun's highlight and the sky's reflection are the
// engine's lighting. The script's `Water.heightAt` runs the same sum, so things float on it.
//
// It reads the scene behind it (`M11-WAT-02`, the texture named `scene`, `scene_grab.rs`): what
// is under the surface shows through, bent by the waves (refraction), fading into the deep colour
// the deeper the water there is (depth colour), with foam where it is shallow against the shore.
// Without a grab (a mirror's or probe's view) it is see-through by `opacity`, as before.

@group(1) @binding(11) var scene: texture_2d<f32>;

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
    // x: how murky (light lost per metre of water), y: how much the waves bend what's under
    // them, z: how far from the shore foam reaches (metres of water depth).
    optics: vec4<f32>,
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
    var foam = smoothstep(0.78, 1.0, crest) * props.foam.a;
    o.normal = n;
    o.metallic = 0.0;
    o.occlusion = 1.0;
    o.emission = vec3<f32>(0.0);
    o.specular = vec4<f32>(0.0);
    if (textureDimensions(scene).x > 1u) {
        // The scene behind: straight behind this pixel, and bent by the waves' tilt.
        let size = g.flags.yz;
        let uv = in.screen / size;
        let far = length(g.camera.xyz - in.world);
        let straight = textureSampleLevel(scene, samp, uv, 0.0);
        let bend = (w.normal.xz) * props.optics.y * 0.06;
        var behind = textureSampleLevel(scene, samp, uv + bend, 0.0);
        // Something in front of the water isn't seen through it: no bend there.
        if (behind.a > 0.0 && behind.a < far) {
            behind = straight;
        }
        // How much water the view ray crosses (the sky behind: as deep as can be), and how much
        // of what's under it comes through.
        let deep = select(1e4, max(behind.a - far, 0.0), behind.a > 0.0);
        let clear = exp(-deep * max(props.optics.x, 0.0));
        // Foam where it is shallow against the shore.
        let shallow = select(1e4, max(straight.a - far, 0.0), straight.a > 0.0);
        let shore = (1.0 - smoothstep(0.0, max(props.optics.z, 1e-3), shallow)) * props.foam.a;
        foam = max(foam, shore);
        let through = clear * (1.0 - fresnel) * (1.0 - foam);
        // The water's own colour where it is deep; what's under it shines through (already lit).
        o.albedo = mix(mix(color, props.foam.rgb, foam), vec3<f32>(0.0), through);
        o.emission = behind.rgb * through / max(g.exposure.x, 1e-6);
        o.smoothness = mix(props.look.x, 0.4, foam);
        o.alpha = 1.0;
        return o;
    }
    color = mix(color, props.foam.rgb, foam);
    o.albedo = color;
    o.smoothness = mix(props.look.x, 0.4, foam);
    // Clearer looking down, more solid at grazing angles and in foam.
    o.alpha = clamp(mix(props.look.y, 1.0, max(fresnel, foam)), 0.0, 1.0);
    return o;
}
