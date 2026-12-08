// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Decal` components as the renderer draws them (`platypus_render::Decal`): the `decal` op keeps
//! each one's settings, and every frame the active ones become boxes on their objects.

use std::collections::BTreeMap;

use platypus_core::Value;
use platypus_core::glam::{Affine3A, Mat4, Vec3};
use platypus_render::Decal;

use platypus_scene::{ScriptObject, ScriptScene};

/// A decal's settings: its object, image, colour (opacity in alpha), box, and its normal map,
/// strength, smoothness (< 0: none), whether it paints its colour and its priority.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DecalSpec {
    pub object: ScriptObject,
    pub texture: Option<u32>,
    pub color: [f32; 4],
    pub size: Vec3,
    pub angle_fade: f32,
    pub normal_texture: Option<u32>,
    pub normal_strength: f32,
    pub smoothness: f32,
    pub paint_color: bool,
    pub priority: i32,
}

impl DecalSpec {
    /// `decal component object texture [r g b a] opacity [sx sy sz] angleFade normalMap
    /// normalStrength smoothness paintColor priority` (from `args[1]`).
    pub(crate) fn parse(args: &[Value]) -> Result<DecalSpec, String> {
        let num = |i: usize| args.get(i).and_then(Value::as_f64);
        let list = |i: usize| -> Vec<f32> {
            match args.get(i) {
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(Value::as_f64)
                    .map(|v| v as f32)
                    .collect(),
                _ => Vec::new(),
            }
        };
        let object = num(1).ok_or("decal needs an object")? as ScriptObject;
        let texture = num(2).map(|t| t as u32).filter(|t| *t != 0);
        let c = list(3);
        let opacity = num(4).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        let color = match c[..] {
            [r, g, b, a, ..] => [r, g, b, a * opacity],
            [r, g, b] => [r, g, b, opacity],
            _ => [1.0, 1.0, 1.0, opacity],
        };
        let s = list(5);
        let size = match s[..] {
            [x, y, z, ..] => Vec3::new(x, y, z).abs().max(Vec3::splat(1e-3)),
            _ => Vec3::ONE,
        };
        Ok(DecalSpec {
            object,
            texture,
            color,
            size,
            angle_fade: num(6).unwrap_or(70.0) as f32,
            normal_texture: num(7).map(|t| t as u32).filter(|t| *t != 0),
            normal_strength: num(8).unwrap_or(1.0) as f32,
            smoothness: num(9).unwrap_or(-1.0) as f32,
            paint_color: !matches!(args.get(10), Some(Value::Bool(false))),
            priority: num(11).unwrap_or(0.0) as i32,
        })
    }
}

/// A decal of the frame with its object's layer and place, for each camera to keep the ones on
/// its layers (`M11-DCL-07`).
#[derive(Clone, Debug)]
pub(crate) struct FrameDecal {
    pub layer: u8,
    pub at: Vec3,
    pub decal: Decal,
}

/// The frame's decals: each active one's box on its object (the object's matrix with the size in).
pub(crate) fn frame_decals(
    decals: &BTreeMap<u32, DecalSpec>,
    scene: &ScriptScene,
    world: impl Fn(ScriptObject) -> Option<Affine3A>,
) -> Vec<FrameDecal> {
    decals
        .values()
        .filter(|d| scene.active(d.object) && d.color[3] > 0.0)
        .filter_map(|d| {
            let w = world(d.object)?;
            Some(FrameDecal {
                layer: scene.object(d.object).map_or(0, |o| scene.scene.layer(o)),
                at: Vec3::from(w.translation),
                decal: Decal {
                    model: Mat4::from(w) * Mat4::from_scale(d.size),
                    color: d.color,
                    texture: d.texture,
                    angle_fade: d.angle_fade,
                    normal_texture: d.normal_texture,
                    normal_strength: d.normal_strength,
                    smoothness: (d.smoothness >= 0.0).then_some(d.smoothness),
                    paint_color: d.paint_color,
                    priority: d.priority,
                },
            })
        })
        .collect()
}
