// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Inverse kinematics (`M11-IK-*`): the solvers the IK components use, on world positions and
//! rotations so they work on any hierarchy. [`two_bone`] bends a limb (upper arm, forearm, hand)
//! so its tip reaches a target, with a hint saying which way the middle joint points; [`aim`]
//! turns a bone so an axis of it points at a target; [`fabrik`] reaches with a chain of any
//! length (forward and backward reaching), and [`chain_rotations`] turns its new positions back
//! into joint rotations. A weight of 0 leaves the pose as it was, 1 solves fully.

use crate::{Q, V3};

/// Lengths under this count as zero.
const EPS: f64 = 1e-9;

fn angle_between(a: V3, b: V3) -> f64 {
    let d = a.magnitude() * b.magnitude();
    if d < EPS {
        0.0
    } else {
        (a.dot(b) / d).clamp(-1.0, 1.0).acos()
    }
}

/// A rotation of `radians` about `axis` (normalised here).
fn about(axis: V3, radians: f64) -> Q {
    Q::angle_axis(radians.to_degrees(), axis)
}

/// Some direction square to `v` (for a straight limb with nothing to say which way it bends).
fn any_perpendicular(v: V3) -> V3 {
    let other = if v.x.abs() < 0.9 { V3::RIGHT } else { V3::UP };
    v.cross(other).normalized()
}

/// A two-bone limb: where its three joints are and how the first two are turned (world).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub root: V3,
    pub mid: V3,
    pub tip: V3,
    pub root_rotation: Q,
    pub mid_rotation: Q,
}

/// The new world rotations of a limb's root and middle joints so its tip reaches `target`
/// (as near as its length allows), its middle joint bending towards `hint` when there is one.
pub fn two_bone(limb: Limb, target: V3, hint: Option<V3>, weight: f64) -> (Q, Q) {
    let Limb {
        root: a,
        mid: b,
        tip: c,
        root_rotation,
        mid_rotation,
    } = limb;
    let (lab, lcb) = (b.sub(a).magnitude(), c.sub(b).magnitude());
    if lab < EPS || lcb < EPS || weight <= 0.0 {
        return (root_rotation, mid_rotation);
    }
    let lat = target
        .sub(a)
        .magnitude()
        .clamp(EPS.max((lab - lcb).abs() + 1e-6), lab + lcb - 1e-6);
    // The bend's plane: the limb's own, else the hint's, else any.
    let mut axis = c.sub(a).cross(b.sub(a));
    if axis.magnitude() < 1e-6 {
        axis = match hint {
            Some(h) => c.sub(a).cross(h.sub(a)),
            None => any_perpendicular(c.sub(a)),
        };
    }
    if axis.magnitude() < 1e-6 {
        axis = any_perpendicular(c.sub(a));
    }
    let axis = axis.normalized();
    // Law of cosines: the angles at the root and the middle joint for the reach wanted.
    let ac_ab_0 = angle_between(c.sub(a), b.sub(a));
    let ba_bc_0 = angle_between(a.sub(b), c.sub(b));
    let ac_ab_1 = ((lcb * lcb - lab * lab - lat * lat) / (-2.0 * lab * lat))
        .clamp(-1.0, 1.0)
        .acos();
    let ba_bc_1 = ((lat * lat - lab * lab - lcb * lcb) / (-2.0 * lab * lcb))
        .clamp(-1.0, 1.0)
        .acos();
    let r0 = about(axis, ac_ab_1 - ac_ab_0);
    let r1 = about(axis, ba_bc_1 - ba_bc_0);
    // Where the joints are once bent: then the whole limb turns to point at the target.
    let b1 = a.add(r0.rotate(b.sub(a)));
    let c1 = b1.add(r0.mul(r1).rotate(c.sub(b)));
    let r2 = Q::from_to_rotation(c1.sub(a), target.sub(a));
    let mut turn = r2.mul(r0);
    // The hint: the limb rolls about its root-to-target line until the middle joint faces it.
    if let Some(h) = hint {
        let line = target.sub(a);
        if line.magnitude() > EPS {
            let n = line.normalized();
            let flat = |v: V3| v.sub(n.scale(v.dot(n)));
            let mid_now = flat(turn.rotate(b.sub(a)));
            let want = flat(h.sub(a));
            if mid_now.magnitude() > 1e-6 && want.magnitude() > 1e-6 {
                let mut angle = angle_between(mid_now, want);
                if mid_now.cross(want).dot(n) < 0.0 {
                    angle = -angle;
                }
                turn = about(n, angle).mul(turn);
            }
        }
    }
    let root_new = turn.mul(root_rotation);
    let mid_new = turn.mul(r1).mul(mid_rotation);
    (
        root_rotation.slerp(root_new, weight),
        mid_rotation.slerp(mid_new, weight),
    )
}

/// The new world rotation of a bone at `position` turned by `rotation` so its local `axis`
/// points at `target`, turning at most `max_degrees` (at or under 0: no limit).
pub fn aim(position: V3, rotation: Q, axis: V3, target: V3, weight: f64, max_degrees: f64) -> Q {
    let want = target.sub(position);
    if want.magnitude() < EPS || weight <= 0.0 {
        return rotation;
    }
    let now = rotation.rotate(axis);
    let mut turn = Q::from_to_rotation(now, want);
    let angle = angle_between(now, want).to_degrees();
    if max_degrees > 0.0 && angle > max_degrees {
        turn = Q::IDENTITY.slerp(turn, max_degrees / angle);
    }
    rotation.slerp(turn.mul(rotation), weight)
}

/// Moves a chain's joints (root first) so its last reaches `target`, keeping each link's length
/// and the root where it is: FABRIK, up to `iterations` passes or until within `tolerance`.
/// Out of reach, the chain points straight at the target.
pub fn fabrik(joints: &[V3], target: V3, iterations: u32, tolerance: f64) -> Vec<V3> {
    fabrik_limited(joints, target, iterations, tolerance, 180.0)
}

/// `d` turned towards `along` until at most `max_degrees` from it (unit vectors).
fn within_cone(along: V3, d: V3, max_degrees: f64) -> V3 {
    let angle = angle_between(along, d).to_degrees();
    if angle <= max_degrees || angle < 1e-9 {
        return d;
    }
    let turn = if angle > 179.999 {
        // Straight back: bend about any axis across the link.
        Q::angle_axis(max_degrees, any_perpendicular(along))
    } else {
        Q::IDENTITY.slerp(Q::from_to_rotation(along, d), max_degrees / angle)
    };
    turn.rotate(along).normalized()
}

/// [`fabrik`] with joint limits (`M11-IK-05`): each joint bends at most `max_bend` degrees from
/// the line of the link before it, so a tail or spine curls instead of folding back on itself.
/// 180 is no limit.
pub fn fabrik_limited(
    joints: &[V3],
    target: V3,
    iterations: u32,
    tolerance: f64,
    max_bend: f64,
) -> Vec<V3> {
    let limited = max_bend < 180.0;
    let mut p = joints.to_vec();
    let n = p.len();
    if n < 2 {
        return p;
    }
    let lengths: Vec<f64> = p.windows(2).map(|w| w[1].sub(w[0]).magnitude()).collect();
    let reach: f64 = lengths.iter().sum();
    let root = p[0];
    if target.sub(root).magnitude() >= reach {
        let dir = target.sub(root).normalized();
        for i in 1..n {
            p[i] = p[i - 1].add(dir.scale(lengths[i - 1]));
        }
        return p;
    }
    for _ in 0..iterations.max(1) {
        if p[n - 1].sub(target).magnitude() <= tolerance {
            break;
        }
        // Backward: the tip on the target, each joint pulled after it.
        p[n - 1] = target;
        for i in (0..n - 1).rev() {
            let d = p[i].sub(p[i + 1]);
            let d = if d.magnitude() < EPS {
                any_perpendicular(V3::UP)
            } else {
                d.normalized()
            };
            p[i] = p[i + 1].add(d.scale(lengths[i]));
        }
        // Forward: the root back in place, each joint pulled after it (and kept within its limit
        // of the link before).
        p[0] = root;
        for i in 1..n {
            let d = p[i].sub(p[i - 1]);
            let mut d = if d.magnitude() < EPS {
                any_perpendicular(V3::UP)
            } else {
                d.normalized()
            };
            if limited && i >= 2 {
                let before = p[i - 1].sub(p[i - 2]);
                if before.magnitude() > EPS {
                    d = within_cone(before.normalized(), d, max_bend);
                }
            }
            p[i] = p[i - 1].add(d.scale(lengths[i - 1]));
        }
    }
    p
}

/// The joints' new world rotations for new positions `to` (from `from`, root first; the last
/// joint keeps its rotation): each turns its link onto the new one, after its parents turned.
pub fn chain_rotations(from: &[V3], rotations: &[Q], to: &[V3], weight: f64) -> Vec<Q> {
    let n = from.len().min(rotations.len()).min(to.len());
    let mut out = rotations.to_vec();
    // How much the joints above have turned the chain so far.
    let mut above = Q::IDENTITY;
    for i in 0..n.saturating_sub(1) {
        let link_now = above.rotate(from[i + 1].sub(from[i]));
        let turn = Q::from_to_rotation(link_now, to[i + 1].sub(to[i]));
        let total = turn.mul(above);
        out[i] = rotations[i].slerp(total.mul(rotations[i]), weight);
        above = Q::IDENTITY.slerp(total, weight);
    }
    if n > 0 {
        out[n - 1] = above.mul(rotations[n - 1]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v3;

    fn near(a: V3, b: V3) -> bool {
        a.sub(b).magnitude() < 1e-6
    }

    /// Where a limb's joints end up with new root and middle rotations.
    fn posed(l: Limb, root: Q, mid: Q) -> (V3, V3) {
        let b = l.root.add(
            root.mul(l.root_rotation.inverse())
                .rotate(l.mid.sub(l.root)),
        );
        let c = b.add(mid.mul(l.mid_rotation.inverse()).rotate(l.tip.sub(l.mid)));
        (b, c)
    }

    fn arm() -> Limb {
        Limb {
            root: V3::ZERO,
            mid: v3(0.0, 1.0, 0.0),
            tip: v3(0.0, 2.0, 0.0),
            root_rotation: Q::IDENTITY,
            mid_rotation: Q::IDENTITY,
        }
    }

    // M11-IK-01
    #[test]
    fn two_bones_reach_the_target_keep_their_lengths_and_bend_towards_the_hint() {
        let l = arm();
        for target in [v3(1.0, 1.0, 0.0), v3(0.5, 0.2, 0.7), v3(-1.2, 0.9, 0.3)] {
            let (r, m) = two_bone(l, target, Some(v3(0.0, 1.0, 1.0)), 1.0);
            let (b, c) = posed(l, r, m);
            assert!(near(c, target), "reached {c:?} for {target:?}");
            assert!(
                (b.magnitude() - 1.0).abs() < 1e-6 && (c.sub(b).magnitude() - 1.0).abs() < 1e-6
            );
        }
        // Straight up to (1, 1, 0), the elbow bends towards +z with the hint there, -z without.
        let (r, m) = two_bone(l, v3(1.0, 1.0, 0.0), Some(v3(0.5, 0.5, 2.0)), 1.0);
        assert!(posed(l, r, m).0.z > 0.3, "towards the hint");
        let (r, m) = two_bone(l, v3(1.0, 1.0, 0.0), Some(v3(0.5, 0.5, -2.0)), 1.0);
        assert!(posed(l, r, m).0.z < -0.3);
        // Out of reach: straight at it.
        let (r, m) = two_bone(l, v3(5.0, 0.0, 0.0), None, 1.0);
        let (_, c) = posed(l, r, m);
        assert!(near(c.normalized(), V3::RIGHT) && (c.magnitude() - 2.0).abs() < 1e-3);
        // Weight 0: untouched.
        assert_eq!(
            two_bone(l, v3(1.0, 1.0, 0.0), None, 0.0),
            (Q::IDENTITY, Q::IDENTITY)
        );
    }

    // M11-IK-02
    #[test]
    fn aim_points_the_axis_at_the_target_within_its_limit() {
        let q = aim(
            V3::ZERO,
            Q::IDENTITY,
            v3(0.0, 0.0, 1.0),
            v3(3.0, 0.0, 0.0),
            1.0,
            0.0,
        );
        assert!(near(q.rotate(v3(0.0, 0.0, 1.0)), V3::RIGHT));
        let q = aim(
            V3::ZERO,
            Q::IDENTITY,
            v3(0.0, 0.0, 1.0),
            v3(3.0, 0.0, 0.0),
            1.0,
            30.0,
        );
        let f = q.rotate(v3(0.0, 0.0, 1.0));
        assert!((angle_between(f, v3(0.0, 0.0, 1.0)).to_degrees() - 30.0).abs() < 1e-6);
    }

    // M11-IK-03
    #[test]
    fn fabrik_reaches_with_any_chain_and_its_rotations_follow() {
        let chain = [
            V3::ZERO,
            v3(0.0, 1.0, 0.0),
            v3(0.0, 2.0, 0.0),
            v3(0.0, 3.0, 0.0),
        ];
        let target = v3(1.5, 1.5, 0.5);
        let p = fabrik(&chain, target, 20, 1e-6);
        assert!(near(p[3], target), "{:?}", p[3]);
        assert!(near(p[0], V3::ZERO));
        for w in p.windows(2) {
            assert!(
                (w[1].sub(w[0]).magnitude() - 1.0).abs() < 1e-6,
                "links keep their length"
            );
        }
        // The rotations put each child where FABRIK did.
        let rots = chain_rotations(&chain, &[Q::IDENTITY; 4], &p, 1.0);
        let mut at = chain[0];
        for i in 0..3 {
            let next = at.add(rots[i].rotate(chain[i + 1].sub(chain[i])));
            assert!(
                near(next, p[i + 1]),
                "joint {}: {next:?} vs {:?}",
                i + 1,
                p[i + 1]
            );
            at = next;
        }
        // Out of reach: straight at the target.
        let far = fabrik(&chain, v3(10.0, 0.0, 0.0), 10, 1e-6);
        assert!(near(far[3], v3(3.0, 0.0, 0.0)));
    }

    // M11-IK-05
    #[test]
    fn a_limited_chain_bends_no_joint_past_its_limit_and_still_reaches_what_it_can() {
        // Five joints straight up; a target low beside the root makes free FABRIK fold the chain.
        let chain: Vec<V3> = (0..5).map(|i| v3(0.0, f64::from(i), 0.0)).collect();
        let target = v3(1.0, 0.5, 0.0);
        let bends = |p: &[V3]| -> f64 {
            p.windows(3)
                .map(|w| angle_between(w[1].sub(w[0]), w[2].sub(w[1])).to_degrees())
                .fold(0.0, f64::max)
        };
        let free = fabrik(&chain, target, 50, 1e-6);
        assert!(bends(&free) > 60.0, "free folds: {}", bends(&free));
        let limited = fabrik_limited(&chain, target, 50, 1e-6, 45.0);
        assert!(bends(&limited) <= 45.0 + 1e-6, "{}", bends(&limited));
        for (w, l) in limited.windows(2).zip(chain.windows(2)) {
            let (a, b) = (w[1].sub(w[0]).magnitude(), l[1].sub(l[0]).magnitude());
            assert!((a - b).abs() < 1e-9, "lengths kept");
        }
        assert!(near(limited[0], V3::ZERO), "root kept");
        // A target it can reach curled within the limit: reached (to a centimetre or so; limits
        // slow FABRIK down).
        let easy = v3(1.5, 3.2, 0.0);
        let p = fabrik_limited(&chain, easy, 50, 1e-6, 45.0);
        assert!(p[4].sub(easy).magnitude() < 0.02, "{:?}", p[4]);
        assert!(bends(&p) <= 45.0 + 1e-6);
        // 180: the same as free FABRIK.
        assert_eq!(fabrik_limited(&chain, target, 50, 1e-6, 180.0), free);
    }
}
