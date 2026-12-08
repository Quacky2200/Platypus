// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Terrain (`builtin:terrain`, made by `Terrain.create`): ground coloured by where it is, no splat
// map needed. Sand up to `levels.x` metres, grass above it, snow from `levels.y`, rock wherever the
// slope is steeper than `levels.z` (a cosine), each band fading into the next over `levels.w`
// metres; a little noise breaks up the bands and the flat colours. The mesh's own normal is used
// (the script works it out from the heights).
//
// Painted layers (`M11-TER-04`, `Terrain.useLayers` / `paint`): with `layers.x` on, the splat map
// (the texture named `splat`, its uv across the whole terrain) weighs four layers, each a texture
// (the material's main, detail, emission and occlusion maps; white without one) repeating every
// `tiling` metres and tinted by its band's colour.

@group(1) @binding(10) var splat: texture_2d<f32>;

struct Properties {
    sand: vec4<f32>,
    grass: vec4<f32>,
    rock: vec4<f32>,
    snow: vec4<f32>,
    // x: sand's top, y: snow's bottom (world metres), z: the cosine of the slope where rock
    // starts, w: how wide each fade is (metres).
    levels: vec4<f32>,
    // x: the noise's size (metres), y: how strongly it shades the colour, z: how far it moves the
    // bands (metres).
    detail: vec4<f32>,
    // x: 1 when painted layers replace the bands.
    layers: vec4<f32>,
    // How many metres each layer's texture repeats over.
    tiling: vec4<f32>,
};

fn terrain_hash(p: vec2<f32>) -> f32 {
    var h = bitcast<u32>(p.x) * 747796405u + bitcast<u32>(p.y) * 2891336453u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h >> 8u) / 16777216.0;
}

// Smooth value noise, 0 to 1.
fn terrain_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = terrain_hash(i);
    let b = terrain_hash(i + vec2<f32>(1.0, 0.0));
    let c = terrain_hash(i + vec2<f32>(0.0, 1.0));
    let d = terrain_hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    if (props.layers.x > 0.5) {
        let w0 = textureSample(splat, samp, in.uv);
        let w = w0 / max(w0.r + w0.g + w0.b + w0.a, 1e-4);
        let t = max(props.tiling, vec4<f32>(0.01));
        let c0 = textureSample(tex, samp, in.world.xz / t.x).rgb * props.sand.rgb;
        let c1 = textureSample(detail_map, samp, in.world.xz / t.y).rgb * props.grass.rgb;
        let c2 = textureSample(emission_map, samp, in.world.xz / t.z).rgb * props.rock.rgb;
        let c3 = textureSample(occlusion_map, samp, in.world.xz / t.w).rgb * props.snow.rgb;
        o.albedo = c0 * w.r + c1 * w.g + c2 * w.b + c3 * w.a;
        o.metallic = 0.0;
        o.smoothness = 0.15 + 0.3 * w.a;
        o.specular = vec4<f32>(0.0);
        // The layers' maps aren't emission or occlusion here.
        o.emission = vec3<f32>(0.0);
        o.occlusion = 1.0;
        return o;
    }
    let size = max(props.detail.x, 0.01);
    let n1 = terrain_noise(in.world.xz / size);
    let n2 = terrain_noise(in.world.xz / (size * 0.23) + vec2<f32>(17.0, 3.0));
    let wobble = (n1 - 0.5) * props.detail.z;
    let y = in.world.y + wobble;
    let fade = max(props.levels.w, 0.01);
    var color = props.grass.rgb;
    var smooth_ = 0.1;
    // Sand below, snow above.
    let sand = 1.0 - smoothstep(props.levels.x - fade, props.levels.x + fade, y);
    color = mix(color, props.sand.rgb, sand);
    smooth_ = mix(smooth_, 0.2, sand);
    let snow = smoothstep(props.levels.y - fade, props.levels.y + fade, y);
    color = mix(color, props.snow.rgb, snow);
    smooth_ = mix(smooth_, 0.45, snow);
    // Rock on steep ground, whatever the height.
    let up = in.normal.y;
    let rock = 1.0 - smoothstep(props.levels.z - 0.08, props.levels.z + 0.08, up + (n2 - 0.5) * 0.1);
    color = mix(color, props.rock.rgb, rock);
    smooth_ = mix(smooth_, 0.25, rock);
    // Shade it a little, so a field of one colour isn't flat.
    color *= 1.0 + (n1 * 0.6 + n2 * 0.4 - 0.5) * props.detail.y;
    o.albedo = max(color, vec3<f32>(0.0));
    o.metallic = 0.0;
    o.smoothness = smooth_;
    o.specular = vec4<f32>(0.0);
    return o;
}
