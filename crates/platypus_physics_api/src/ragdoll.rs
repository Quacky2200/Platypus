// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Ragdoll` (`M11-RAG-*`): a ragdoll made from a skeleton, which animation drives until it goes
//! limp. `Ragdoll.build(hips)` walks the bones under `hips`: each bone with a child gets a
//! `Rigidbody` (kinematic, so it follows the animation and keeps the speed it had), a collider
//! from it to its longest child (a capsule when the bone points along its own y, as exported
//! skeletons do, otherwise a sphere half way) and, below the first, a `CharacterJoint` to its
//! parent bone's body with swing and twist limits. The mass is spread by bone length.
//! `Ragdoll.setActive(hips, true)` makes the bodies dynamic: the figure falls as it was moving
//! (switch its `Animator` off first, or it keeps posing the bones). `Ragdoll.restore(hips)` puts
//! every bone back where it was built and makes the bodies kinematic again.

use std::cell::RefCell;

use platypus_math::{Q, V3};
use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::ts_api;

use crate::*;

struct Bone {
    object: ObjectId,
    /// Its body (none for a tip, which follows its parent).
    body: Option<RigidbodyRef>,
    rest: (V3, Q),
}

struct Built {
    root: ObjectId,
    bones: Vec<Bone>,
    active: bool,
    /// Getting up: the pose it lay in (local, per bone) and how far into the blend back to the
    /// animation it is (seconds done, seconds in all).
    get_up: Option<(Pose, f64, f64)>,
}

/// Each bone's local position and rotation.
type Pose = Vec<(V3, Q)>;

thread_local! {
    static RAGDOLLS: RefCell<Vec<Built>> = const { RefCell::new(Vec::new()) };
}

/// Forgets every ragdoll (a new run).
pub fn reset() {
    RAGDOLLS.with(|r| r.borrow_mut().clear());
}

fn children(o: ObjectId) -> Vec<ObjectId> {
    platypus_scene::api::with_scene(|s| s.children(o).to_vec()).unwrap_or_default()
}

/// How a ragdoll is built.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub total_mass: f64,
    /// A collider's radius as a share of its bone's length.
    pub thickness: f64,
    pub swing: f64,
    pub twist: f64,
}

/// Builds the ragdoll of the bones under `root` (any one built before is replaced); how many
/// bodies it made.
pub fn build(root: ObjectId, o: Options) -> usize {
    remove(root);
    // Every bone under the root, parents first.
    let mut order = vec![root];
    let mut i = 0;
    while i < order.len() {
        let kids = children(order[i]);
        order.extend(kids);
        i += 1;
    }
    // The bones that get bodies: those with a child, each with the child its collider reaches.
    let reach: Vec<(ObjectId, Option<V3>)> = order
        .iter()
        .map(|&b| {
            let end = children(b)
                .into_iter()
                .map(scene::local_position)
                .max_by(|x, y| x.magnitude().total_cmp(&y.magnitude()))
                .filter(|v| v.magnitude() > 1e-4);
            (b, end)
        })
        .collect();
    let total_length: f64 = reach.iter().filter_map(|(_, e)| e.map(V3::magnitude)).sum();
    let mut bones: Vec<Bone> = Vec::new();
    for (b, end) in reach {
        let rest = (scene::local_position(b), scene::local_rotation(b));
        let Some(end) = end else {
            bones.push(Bone {
                object: b,
                body: None,
                rest,
            });
            continue;
        };
        let len = end.magnitude();
        let radius = (len * o.thickness).max(0.01);
        let along_y = end.normalized().y.abs() > 30f64.to_radians().cos();
        if along_y {
            let c = CapsuleColliderRef::attach(b);
            c.set_center(end.scale(0.5));
            c.set_radius(radius);
            c.set_height(len.max(radius * 2.0));
        } else {
            let c = SphereColliderRef::attach(b);
            c.set_center(end.scale(0.5));
            c.set_radius((len * 0.5).max(radius));
        }
        let body = RigidbodyRef::attach(b);
        body.set_mass((o.total_mass * len / total_length.max(1e-6)).max(0.05));
        body.set_is_kinematic(true);
        // Joined to the nearest bone above with a body (the bones are in order, parents first).
        let mut parent_body = None;
        let mut up = b;
        while up != root {
            let Some(next) = platypus_scene::api::with_scene(|s| s.parent(up)).flatten() else {
                break;
            };
            up = next;
            if let Some(body) = bones.iter().find(|x| x.object == up).and_then(|x| x.body) {
                parent_body = Some(body);
                break;
            }
        }
        if let Some(pb) = parent_body {
            let j = CharacterJointRef::attach(b);
            j.set_connected_body(pb);
            j.set_swing_limit(o.swing);
            j.set_twist_limit(o.twist);
            // The limits about the bone itself: twist along its length, swing across it.
            j.set_twist_axis(end.normalized());
        }
        bones.push(Bone {
            object: b,
            body: Some(body),
            rest,
        });
    }
    let made = bones.iter().filter(|b| b.body.is_some()).count();
    RAGDOLLS.with(|r| {
        r.borrow_mut().push(Built {
            root,
            bones,
            active: false,
            get_up: None,
        })
    });
    made
}

fn with_built<R>(root: ObjectId, f: impl FnOnce(&mut Built) -> R) -> Option<R> {
    RAGDOLLS.with(|r| r.borrow_mut().iter_mut().find(|b| b.root == root).map(f))
}

/// Takes the ragdoll of `root` apart: its bodies, colliders and joints go.
pub fn remove(root: ObjectId) -> bool {
    let Some(built) = RAGDOLLS.with(|r| {
        let mut r = r.borrow_mut();
        let i = r.iter().position(|b| b.root == root)?;
        Some(r.remove(i))
    }) else {
        return false;
    };
    for bone in built.bones.iter().filter(|b| b.body.is_some()) {
        let o = bone.object;
        let j = CharacterJointRef::find_on(o);
        if j.0 != 0 {
            j.destroy();
        }
        let c = CapsuleColliderRef::find_on(o);
        if c.0 != 0 {
            c.destroy();
        }
        let s = SphereColliderRef::find_on(o);
        if s.0 != 0 {
            s.destroy();
        }
        if let Some(b) = bone.body {
            b.destroy();
        }
    }
    true
}

/// Makes the ragdoll limp (`on`: its bodies dynamic) or animated again (kinematic).
pub fn set_active(root: ObjectId, on: bool) -> bool {
    let Some(bodies) = with_built(root, |b| {
        b.active = on;
        b.bones.iter().filter_map(|x| x.body).collect::<Vec<_>>()
    }) else {
        return false;
    };
    for body in bodies {
        body.set_is_kinematic(!on);
    }
    true
}

/// Starts getting up (`M11-RAG-04`): the bodies go kinematic where they lie, and over `seconds`
/// each bone blends from the pose it lay in to the pose the animation gives it ([`late_update`]).
/// The figure's `Animator` should be on again (playing a get-up clip, say), and its top object
/// moved to where the hips lie first if the clip starts from there.
pub fn blend_to_animation(root: ObjectId, seconds: f64) -> bool {
    let Some(bones) = with_built(root, |b| {
        b.active = false;
        b.bones
            .iter()
            .map(|x| (x.object, x.body))
            .collect::<Vec<_>>()
    }) else {
        return false;
    };
    let mut lying = Vec::with_capacity(bones.len());
    for (o, body) in bones {
        if let Some(b) = body {
            b.set_is_kinematic(true);
            b.set_velocity(V3::ZERO);
            b.set_angular_velocity(V3::ZERO);
        }
        lying.push((scene::local_position(o), scene::local_rotation(o)));
    }
    with_built(root, |b| b.get_up = Some((lying, 0.0, seconds.max(1e-3))));
    true
}

/// Blends ragdolls that are getting up from where they lay to the pose the animation gave their
/// bones this frame. The host calls it once a frame, after the animators and before IK.
pub fn late_update(dt: f64) {
    let rising: Vec<(Vec<ObjectId>, Pose, f64)> = RAGDOLLS.with(|r| {
        let mut r = r.borrow_mut();
        let mut out = Vec::new();
        for b in r.iter_mut() {
            let Some((lying, done, all)) = &mut b.get_up else {
                continue;
            };
            *done += dt.max(0.0);
            let t = (*done / *all).min(1.0);
            // Eased in and out: no jolt at either end.
            let k = t * t * (3.0 - 2.0 * t);
            out.push((b.bones.iter().map(|x| x.object).collect(), lying.clone(), k));
            if t >= 1.0 {
                b.get_up = None;
            }
        }
        out
    });
    for (bones, lying, k) in rising {
        for (o, (p, q)) in bones.into_iter().zip(lying) {
            let (ap, aq) = (scene::local_position(o), scene::local_rotation(o));
            scene::set_local_position(o, p.add(ap.sub(p).scale(k)));
            scene::set_local_rotation(o, q.slerp(aq, k));
        }
    }
}

/// Puts every bone back where it was when built, kinematic again.
pub fn restore(root: ObjectId) -> bool {
    let Some(bones) = with_built(root, |b| {
        b.active = false;
        b.get_up = None;
        b.bones
            .iter()
            .map(|x| (x.object, x.body, x.rest))
            .collect::<Vec<_>>()
    }) else {
        return false;
    };
    for (o, body, (p, r)) in bones {
        if let Some(b) = body {
            b.set_is_kinematic(true);
            b.set_velocity(V3::ZERO);
            b.set_angular_velocity(V3::ZERO);
        }
        scene::set_local_position(o, p);
        scene::set_local_rotation(o, r);
    }
    true
}

/// Ragdolls made from skeletons: `Ragdoll.build(hips)`, then `Ragdoll.setActive(hips, true)` to
/// let it fall (with the figure's `Animator` switched off). See docs/physics-and-audio.md, "Ragdolls".
#[ts_api(namespace = "Ragdoll", handles(GameObject = ObjectId))]
pub mod ragdoll_api {
    use platypus_scene::ObjectId;

    /// Gives the bones under `root` (the hips) bodies, colliders and joints, kinematic until
    /// `setActive`; returns how many bodies it made. `totalMass` (kg, 70) is spread by bone
    /// length; `thickness` is a collider's radius over its bone's length (0.2); `swingLimit` and
    /// `twistLimit` (degrees, 45 and 25) limit each joint.
    #[optional(total_mass = 70, thickness = 0.2, swing_limit = 45, twist_limit = 25)]
    pub fn build(
        root: ObjectId,
        total_mass: f64,
        thickness: f64,
        swing_limit: f64,
        twist_limit: f64,
    ) -> f64 {
        super::build(
            root,
            super::Options {
                total_mass,
                thickness,
                swing: swing_limit,
                twist: twist_limit,
            },
        ) as f64
    }

    /// `true`: the ragdoll goes limp (its bodies dynamic, keeping the speed the animation gave
    /// them); `false`: kinematic again, following the bones. False when `root` has no ragdoll.
    pub fn set_active(root: ObjectId, on: bool) -> bool {
        super::set_active(root, on)
    }

    /// Whether the ragdoll of `root` is limp.
    pub fn is_active(root: ObjectId) -> bool {
        super::with_built(root, |b| b.active).unwrap_or(false)
    }

    /// Puts every bone back where it was built, kinematic again.
    pub fn restore(root: ObjectId) -> bool {
        super::restore(root)
    }

    /// Gets up: the bodies stop where they lie (kinematic again) and over `seconds` (0.5) each
    /// bone blends from that pose to the one its animation gives it. Switch the `Animator` back
    /// on first, playing a get-up clip; move the figure to the hips if the clip starts there.
    #[optional(seconds = 0.5)]
    pub fn blend_to_animation(root: ObjectId, seconds: f64) -> bool {
        super::blend_to_animation(root, seconds)
    }

    /// Whether the ragdoll of `root` is still blending back to its animation.
    pub fn is_getting_up(root: ObjectId) -> bool {
        super::with_built(root, |b| b.get_up.is_some()).unwrap_or(false)
    }

    /// Takes the ragdoll apart (its bodies, colliders and joints).
    pub fn remove(root: ObjectId) -> bool {
        super::remove(root)
    }
}
