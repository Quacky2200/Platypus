// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Humanoid retargeting (`M11-RTG-*`, `AnimationClip.retarget`): a clip made for one skeleton
//! played on another. Bones are matched by their humanoid names, whatever a rig calls them
//! (`mixamorig:LeftUpLeg`, `thigh.L`, `LeftUpperLeg` are all the left upper leg). Both skeletons
//! stand in the same rest pose when it is called (a T-pose, say). The clip is sampled on the
//! source frame by frame; each matched target bone gets the turn its source bone made from rest,
//! in world space (`target = source now * source rest⁻¹ * target rest`), so rigs whose bones point
//! different ways still move alike; the hips also move, scaled by the hips' heights. The result is
//! a new clip of the target's bones (local rotations, and the hips' local position), keyed at a
//! frame rate with smooth tangents.

use std::collections::HashMap;

use platypus_animation::{Binding, ClipId, Curve, Keyframe, NoComponents, World};
use platypus_core::glam::{Quat, Vec3};
use platypus_scene::{ObjectId, Scene, Transform};

/// The humanoid name of a bone (`left upperleg`, `hips`), or its own simplified name when it isn't
/// one of the humanoid bones (fingers, props), so rigs of one convention still match.
pub fn humanoid_key(name: &str) -> String {
    // Namespaces and armature prefixes: `mixamorig:Hips`, `Armature|Hips`.
    let base = name
        .rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_lowercase();
    // A side as `.L` / `_l` / `-L` at the end or `L_` / `l.` at the start, or the word.
    let (mut side, mut rest) = ("", base.as_str());
    for (suffix, s) in [
        (".l", "left"),
        ("_l", "left"),
        ("-l", "left"),
        (".r", "right"),
        ("_r", "right"),
        ("-r", "right"),
    ] {
        if let Some(r) = rest.strip_suffix(suffix) {
            (side, rest) = (s, r);
        }
    }
    for (prefix, s) in [
        ("l_", "left"),
        ("l.", "left"),
        ("r_", "right"),
        ("r.", "right"),
    ] {
        if side.is_empty()
            && let Some(r) = rest.strip_prefix(prefix)
        {
            (side, rest) = (s, r);
        }
    }
    let mut word: String = rest.chars().filter(char::is_ascii_alphanumeric).collect();
    for (w, s) in [("left", "left"), ("right", "right")] {
        if side.is_empty()
            && let Some(i) = word.find(w)
        {
            side = s;
            word.replace_range(i..i + w.len(), "");
        }
    }
    let part = match word.as_str() {
        "hips" | "pelvis" | "hip" | "root" => "hips",
        "spine" | "spine0" | "spine01" => "spine",
        "spine1" | "chest" | "spine02" => "chest",
        "spine2" | "upperchest" | "spine03" => "upperchest",
        "neck" | "neck1" | "neck01" => "neck",
        "head" => "head",
        "shoulder" | "clavicle" | "collar" => "shoulder",
        "arm" | "upperarm" | "uparm" => "upperarm",
        "forearm" | "lowerarm" | "elbow" => "lowerarm",
        "hand" | "wrist" => "hand",
        "upleg" | "upperleg" | "thigh" => "upperleg",
        "leg" | "lowerleg" | "calf" | "shin" | "knee" => "lowerleg",
        "foot" | "ankle" => "foot",
        "toebase" | "toe" | "toes" | "ball" => "toes",
        other => other,
    };
    if side.is_empty() {
        part.to_owned()
    } else {
        format!("{side} {part}")
    }
}

/// Every object under `root` (it too), parents first.
fn descendants(scene: &Scene, root: ObjectId) -> Vec<ObjectId> {
    let mut all = vec![root];
    let mut i = 0;
    while i < all.len() {
        all.extend_from_slice(scene.children(all[i]));
        i += 1;
    }
    all
}

/// `o`'s path under `root` by child names ("" for the root itself).
fn path_under(scene: &Scene, root: ObjectId, o: ObjectId) -> String {
    let mut names = Vec::new();
    let mut at = o;
    while at != root {
        names.push(scene.name(at).unwrap_or_default().to_owned());
        match scene.parent(at) {
            Some(p) => at = p,
            None => break,
        }
    }
    names.reverse();
    names.join("/")
}

/// A key per sample with slopes from its neighbours (smooth through the samples).
fn smooth_curve(times: &[f64], values: &[f64]) -> Curve {
    let n = values.len();
    let slope = |a: usize, b: usize| {
        let dt = times[b] - times[a];
        if dt > 0.0 {
            (values[b] - values[a]) / dt
        } else {
            0.0
        }
    };
    let keys = (0..n)
        .map(|i| {
            let s = slope(i.saturating_sub(1), (i + 1).min(n - 1));
            Keyframe {
                time: times[i],
                value: values[i],
                in_tangent: s,
                out_tangent: s,
            }
        })
        .collect();
    Curve::new(keys)
}

/// Bakes `clip`, made for the skeleton under `source`, for the one under `target` (see the
/// module). Both skeletons are left as they were. An error when no bones match.
pub fn retarget(
    world: &mut World,
    scene: &mut Scene,
    clip: ClipId,
    source: ObjectId,
    target: ObjectId,
    fps: f64,
) -> Result<ClipId, String> {
    let src_bones = descendants(scene, source);
    let tgt_bones = descendants(scene, target);
    let key_of = |o: ObjectId| humanoid_key(scene.name(o).unwrap_or_default());
    // Target bones by humanoid name (a name twice is ambiguous: left out).
    let mut by_key: HashMap<String, Option<ObjectId>> = HashMap::new();
    for &o in &tgt_bones {
        by_key
            .entry(key_of(o))
            .and_modify(|e| *e = None)
            .or_insert(Some(o));
    }
    let src_by_key: HashMap<String, ObjectId> = src_bones.iter().map(|&o| (key_of(o), o)).collect();
    // Pairs in the target's order (parents first), with both rest rotations in world space.
    let pairs: Vec<(ObjectId, ObjectId, Quat, Quat)> = tgt_bones
        .iter()
        .filter_map(|&t| {
            let k = key_of(t);
            let s = *src_by_key.get(&k)?;
            by_key.get(&k).copied().flatten()?;
            Some((s, t, scene.world(s).rotation, scene.world(t).rotation))
        })
        .collect();
    if pairs.is_empty() {
        return Err("no bones of the two skeletons share a humanoid name".into());
    }
    // The hips (else the topmost pair) carry the move, scaled by the hips' heights.
    let hips = pairs
        .iter()
        .position(|p| key_of(p.1) == "hips")
        .unwrap_or(0);
    let (src_hips_rest, tgt_hips_rest) = (
        scene.world(pairs[hips].0).position,
        scene.world(pairs[hips].1).position,
    );
    let height = |hip: Vec3, root: ObjectId| hip.y - scene.world(root).position.y;
    let (hs, ht) = (height(src_hips_rest, source), height(tgt_hips_rest, target));
    let scale = if hs.abs() > 1e-4 { ht / hs } else { 1.0 };
    // Rest poses, to put back.
    let rest: Vec<(ObjectId, Transform)> = src_bones
        .iter()
        .chain(&tgt_bones)
        .filter_map(|&o| Some((o, scene.local(o)?)))
        .collect();
    let fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    };
    let length = world.clip_length(clip);
    let frames = ((length * fps).ceil() as usize).max(1);
    let times: Vec<f64> = (0..=frames).map(|k| (k as f64 / fps).min(length)).collect();
    let mut rotations: Vec<Vec<Quat>> = vec![Vec::with_capacity(times.len()); pairs.len()];
    let mut hips_moves: Vec<Vec3> = Vec::with_capacity(times.len());
    for &t in &times {
        platypus_animation::sample(scene, world, &mut NoComponents, source, clip, t);
        for (i, &(s, tg, rs, rt)) in pairs.iter().enumerate() {
            let now = scene.world(s);
            let q = (now.rotation * rs.inverse() * rt).normalize();
            let at = if i == hips {
                tgt_hips_rest + (now.position - src_hips_rest) * scale
            } else {
                scene.world(tg).position
            };
            scene.set_world(tg, at, q);
            let local = scene.local(tg).unwrap_or(Transform::IDENTITY);
            // The same hemisphere as the last key, so the curves don't flip.
            let mut lq = local.rotation;
            if let Some(prev) = rotations[i].last()
                && prev.dot(lq) < 0.0
            {
                lq = -lq;
            }
            rotations[i].push(lq);
            if i == hips {
                hips_moves.push(local.position);
            }
        }
    }
    for (o, t) in rest {
        scene.set_local(o, t);
    }
    // The new clip: four rotation curves per bone, three position curves for the hips.
    let mut out = platypus_animation::clip::Clip::new(&format!(
        "{} (retargeted)",
        world.clip(clip).map_or("clip", |c| c.name.as_str())
    ));
    if let Some(c) = world.clip(clip) {
        (out.wrap_mode, out.frame_rate, out.events) = (c.wrap_mode, fps, c.events.clone());
    }
    let mut bind = |world: &mut World, path: &str, property: &str, values: Vec<f64>| {
        let curve = world.add_curve(smooth_curve(&times, &values));
        out.bindings.push(Binding {
            path: path.to_owned(),
            type_name: "Transform".into(),
            property: property.into(),
            curve,
        });
    };
    for (i, &(_, tg, _, _)) in pairs.iter().enumerate() {
        let path = path_under(scene, target, tg);
        let q = &rotations[i];
        bind(
            world,
            &path,
            "localRotation.x",
            q.iter().map(|q| f64::from(q.x)).collect(),
        );
        bind(
            world,
            &path,
            "localRotation.y",
            q.iter().map(|q| f64::from(q.y)).collect(),
        );
        bind(
            world,
            &path,
            "localRotation.z",
            q.iter().map(|q| f64::from(q.z)).collect(),
        );
        bind(
            world,
            &path,
            "localRotation.w",
            q.iter().map(|q| f64::from(q.w)).collect(),
        );
        if i == hips {
            let p = &hips_moves;
            bind(
                world,
                &path,
                "localPosition.x",
                p.iter().map(|p| f64::from(p.x)).collect(),
            );
            bind(
                world,
                &path,
                "localPosition.y",
                p.iter().map(|p| f64::from(p.y)).collect(),
            );
            bind(
                world,
                &path,
                "localPosition.z",
                p.iter().map(|p| f64::from(p.z)).collect(),
            );
        }
    }
    Ok(world.add_clip(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-RTG-01
    #[test]
    fn humanoid_names_match_across_rig_conventions() {
        for (a, b) in [
            ("mixamorig:LeftUpLeg", "thigh.L"),
            ("LeftUpperLeg", "L_Thigh"),
            ("mixamorig:RightForeArm", "lowerarm_r"),
            ("Hips", "pelvis"),
            ("mixamorig:Spine1", "Chest"),
            ("Armature|Head", "head"),
            ("mixamorig:LeftToeBase", "toe.L"),
        ] {
            assert_eq!(humanoid_key(a), humanoid_key(b), "{a} / {b}");
        }
        assert_ne!(humanoid_key("LeftHand"), humanoid_key("RightHand"));
        assert_eq!(humanoid_key("mixamorig:LeftHandIndex1"), "left handindex1");
    }

    fn bone(
        scene: &mut Scene,
        name: &str,
        parent: Option<ObjectId>,
        at: Vec3,
        turn: Quat,
    ) -> ObjectId {
        let o = scene.create(name);
        scene.set_parent(o, parent, false);
        scene.set_world(o, at, turn);
        o
    }

    // M11-RTG-02
    #[test]
    fn a_clip_retargeted_to_a_taller_rig_with_other_names_and_bone_axes_moves_it_alike() {
        let mut scene = Scene::new();
        let mut world = World::default();
        // A Mixamo-style source, one metre to the hips, its bones unturned.
        let src = bone(&mut scene, "src", None, Vec3::ZERO, Quat::IDENTITY);
        let hips = bone(
            &mut scene,
            "mixamorig:Hips",
            Some(src),
            Vec3::Y,
            Quat::IDENTITY,
        );
        let thigh = bone(
            &mut scene,
            "mixamorig:LeftUpLeg",
            Some(hips),
            Vec3::new(0.1, 0.9, 0.0),
            Quat::IDENTITY,
        );
        bone(
            &mut scene,
            "mixamorig:LeftLeg",
            Some(thigh),
            Vec3::new(0.1, 0.5, 0.0),
            Quat::IDENTITY,
        );
        // A Blender-style target twice as tall, its bones turned 90 degrees about z at rest.
        let rest = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let tgt = bone(
            &mut scene,
            "tgt",
            None,
            Vec3::new(5.0, 0.0, 0.0),
            Quat::IDENTITY,
        );
        let pelvis = bone(
            &mut scene,
            "pelvis",
            Some(tgt),
            Vec3::new(5.0, 2.0, 0.0),
            rest,
        );
        let t_thigh = bone(
            &mut scene,
            "thigh.L",
            Some(pelvis),
            Vec3::new(5.2, 1.8, 0.0),
            rest,
        );
        bone(
            &mut scene,
            "calf.L",
            Some(t_thigh),
            Vec3::new(5.2, 1.0, 0.0),
            rest,
        );
        let thigh_rest = scene.world(t_thigh).rotation;
        // The clip: the left thigh swings 45 degrees about x and the hips rise 0.2 m in a second.
        let swing = Quat::from_rotation_x(std::f32::consts::FRAC_PI_4);
        let mut clip = platypus_animation::clip::Clip::new("kick");
        let mut key = |path: &str, property: &str, a: f64, b: f64| {
            let curve = world.add_curve(Curve::new(vec![
                Keyframe::new(0.0, a),
                Keyframe::new(1.0, b),
            ]));
            clip.bindings.push(Binding {
                path: path.into(),
                type_name: "Transform".into(),
                property: property.into(),
                curve,
            });
        };
        let leg = "mixamorig:Hips/mixamorig:LeftUpLeg";
        key(leg, "localRotation.x", 0.0, f64::from(swing.x));
        key(leg, "localRotation.y", 0.0, 0.0);
        key(leg, "localRotation.z", 0.0, 0.0);
        key(leg, "localRotation.w", 1.0, f64::from(swing.w));
        key("mixamorig:Hips", "localPosition.x", 0.0, 0.0);
        key("mixamorig:Hips", "localPosition.y", 1.0, 1.2);
        key("mixamorig:Hips", "localPosition.z", 0.0, 0.0);
        let clip = world.add_clip(clip);
        let made = retarget(&mut world, &mut scene, clip, src, tgt, 30.0).unwrap();
        // Both skeletons are as they were.
        assert_eq!(scene.world(t_thigh).rotation, thigh_rest);
        assert!((scene.world(hips).position.y - 1.0).abs() < 1e-6);
        // Played on the target at the end: the thigh turned 45 degrees about world x from its
        // own rest, the hips up 0.4 m (0.2 m times twice the height).
        platypus_animation::sample(&mut scene, &world, &mut NoComponents, tgt, made, 1.0);
        let want = swing * thigh_rest;
        let got = scene.world(t_thigh).rotation;
        assert!(got.dot(want).abs() > 0.9999, "{got:?} vs {want:?}");
        assert!(
            (scene.world(pelvis).position.y - 2.4).abs() < 1e-3,
            "{}",
            scene.world(pelvis).position
        );
        // Half way: half the swing.
        platypus_animation::sample(&mut scene, &world, &mut NoComponents, tgt, made, 0.5);
        let half = scene.world(t_thigh).rotation * thigh_rest.inverse();
        assert!((half.angle_between(Quat::IDENTITY).to_degrees() - 22.5).abs() < 1.0);
        assert_eq!(world.clip(made).unwrap().name, "kick (retargeted)");
        // Nothing in common: refused.
        let lone = bone(&mut scene, "box", None, Vec3::ZERO, Quat::IDENTITY);
        assert!(retarget(&mut world, &mut scene, clip, src, lone, 30.0).is_err());
    }
}
