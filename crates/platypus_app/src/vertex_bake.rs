// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Baking vertex animations (`M11-VAT-*`, `VertexAnimation.bake`): the model's top object is
//! posed with the clip at each frame's time (the script API's `sampleAnimation`), the skinned
//! renderer's bones read from the scene, and every vertex of its mesh skinned on the CPU, relative
//! to the top object. The renderer keeps the frames (`platypus_render::VertexAnimationData`).

use platypus_core::glam::{Mat3, Mat4, Vec3};
use platypus_render::{MeshData, VertexAnimationData};
use platypus_render_api::VertexAnimationInfo;
use platypus_scene::ScriptScene;

/// The most frames a bake takes (a long clip at a high rate would fill the atlas).
const MAX_FRAMES: f64 = 600.0;

/// Bakes `info`: the mesh it baked and its frames, nothing yet when the mesh or bones aren't there
/// yet (a model still loading), or why it can't be baked.
pub(crate) fn bake(
    info: &VertexAnimationInfo,
    scene: &mut ScriptScene,
    mesh_of: impl Fn(u32) -> Option<MeshData>,
    bindposes_of: impl Fn(u32) -> Vec<f64>,
) -> Result<Option<(u32, VertexAnimationData)>, String> {
    let Some((mesh_id, bones)) =
        platypus_render_api::read_skinned_mesh_renderer(info.renderer, |d| {
            (d.mesh, d.bones.clone())
        })
    else {
        return Err("the SkinnedMeshRenderer is gone".into());
    };
    let Some(mesh) = mesh_of(mesh_id) else {
        return Ok(None);
    };
    if mesh.joints.len() != mesh.positions.len() {
        return Err("its mesh has no bone weights".into());
    }
    let flat = bindposes_of(mesh_id);
    if bones.is_empty() || flat.len() != bones.len() * 16 {
        return Ok(None);
    }
    let bindposes: Vec<Mat4> = flat
        .as_chunks::<16>()
        .0
        .iter()
        .map(|p| Mat4::from_cols_array(&p.map(|v| v as f32)))
        .collect();
    let length = info.clip.length();
    let frames = (length * info.fps).round().clamp(1.0, MAX_FRAMES) as u32;
    let vertex_count = mesh.positions.len() as u32;
    let mut out = VertexAnimationData {
        vertex_count,
        frames,
        fps: info.fps as f32,
        positions: Vec::with_capacity((vertex_count * frames) as usize),
        normals: Vec::with_capacity((vertex_count * frames) as usize),
    };
    for f in 0..frames {
        // The frames loop: the last one leads back into the first.
        let time = f64::from(f) / info.fps;
        let matrices = {
            let _scope = platypus_scene::api::enter(&mut scene.scene);
            info.clip.sample_animation(info.root, time);
            platypus_scene::api::with_scene(|s| {
                s.update_world();
                let to_root = Mat4::from(s.world_matrix(info.root)).inverse();
                bones
                    .iter()
                    .zip(&bindposes)
                    .map(|(b, bp)| to_root * Mat4::from(s.world_matrix(*b)) * *bp)
                    .collect::<Vec<Mat4>>()
            })
            .ok_or("no scene to pose")?
        };
        for v in 0..vertex_count as usize {
            let (j, w) = (mesh.joints[v], mesh.weights[v]);
            let mut m = Mat4::ZERO;
            for k in 0..4 {
                if w[k] != 0.0
                    && let Some(b) = matrices.get(usize::from(j[k]))
                {
                    m += *b * w[k];
                }
            }
            let p = m.transform_point3(Vec3::from(mesh.positions[v]));
            let n = (Mat3::from_mat4(m) * Vec3::from(mesh.normals[v])).normalize_or_zero();
            out.positions.push(p.to_array());
            out.normals.push(n.to_array());
        }
    }
    Ok(Some((mesh_id, out)))
}
