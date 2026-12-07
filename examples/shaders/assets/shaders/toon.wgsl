// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Toon: each light's share looked up in a ramp texture (`Material.setTexture("ramp", ..)`) by
// how squarely it falls, so the shading comes in flat bands, with a hard rim of light at the
// silhouette and a small sharp highlight.

struct Properties {
    rim: f32,
};

@group(1) @binding(10) var ramp: texture_2d<f32>;

fn lighting(li: LightIn) -> LightOut {
    // The ramp across 0..1 for a light from behind to head on (wrapped, so the dark side reads).
    let x = clamp(li.ndl * 0.5 + 0.5, 0.0, 1.0);
    let band = textureSampleLevel(ramp, samp, vec2<f32>(x, 0.5), 0.0).rgb;
    let h = normalize(li.light + li.view);
    let highlight = step(0.96, dot(li.normal, h)) * step(0.0, li.ndl);
    let rim = step(1.0 - props.rim, 1.0 - max(dot(li.normal, li.view), 0.0)) * step(0.0, li.ndl);
    return LightOut(li.albedo * li.color * (band + rim), li.color * highlight);
}
