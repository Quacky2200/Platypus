// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A bounding volume hierarchy over triangles, for rays that find the nearest hit or just
//! whether anything is in the way.

use platypus_core::glam::Vec3;

/// A triangle in world space (two-sided: rays hit either face).
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [Vec3; 3],
    /// Diffuse reflectance, linear.
    pub albedo: [f32; 3],
    /// Light it gives off on its own, linear.
    pub emission: [f32; 3],
}

impl Tri {
    /// The geometric normal (counter-clockwise front), zero for a degenerate triangle.
    pub fn normal(&self) -> Vec3 {
        (self.p[1] - self.p[0])
            .cross(self.p[2] - self.p[0])
            .normalize_or_zero()
    }
}

/// Where a ray met a triangle.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub tri: usize,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// An inner node: the left child (the right one follows the left's subtree). A leaf:
    /// the first triangle in `order`.
    first: u32,
    /// Triangles in a leaf (0: an inner node).
    count: u32,
    /// An inner node: the right child.
    right: u32,
}

/// The triangles with their hierarchy.
#[derive(Debug, Default)]
pub struct Bvh {
    pub tris: Vec<Tri>,
    nodes: Vec<Node>,
    order: Vec<u32>,
}

const LEAF: usize = 4;

impl Bvh {
    pub fn new(tris: Vec<Tri>) -> Self {
        let mut bvh = Bvh {
            order: (0..tris.len() as u32).collect(),
            tris,
            nodes: Vec::new(),
        };
        if !bvh.tris.is_empty() {
            let n = bvh.tris.len();
            bvh.build(0, n);
        }
        bvh
    }

    fn bounds(&self, from: usize, to: usize) -> (Vec3, Vec3) {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &i in &self.order[from..to] {
            for p in self.tris[i as usize].p {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        (lo, hi)
    }

    /// Builds the subtree over `order[from..to]`, returning its node's index.
    fn build(&mut self, from: usize, to: usize) -> u32 {
        let (lo, hi) = self.bounds(from, to);
        let at = self.nodes.len() as u32;
        self.nodes.push(Node {
            lo,
            hi,
            first: from as u32,
            count: (to - from) as u32,
            right: 0,
        });
        if to - from <= LEAF {
            return at;
        }
        // Split at the median centroid along the longest axis.
        let size = hi - lo;
        let axis = if size.x >= size.y && size.x >= size.z {
            0
        } else if size.y >= size.z {
            1
        } else {
            2
        };
        let tris = &self.tris;
        let centre = |i: &u32| {
            let t = &tris[*i as usize];
            (t.p[0] + t.p[1] + t.p[2])[axis]
        };
        self.order[from..to].sort_by(|a, b| centre(a).total_cmp(&centre(b)));
        let mid = (from + to) / 2;
        let left = self.build(from, mid);
        let right = self.build(mid, to);
        let node = &mut self.nodes[at as usize];
        node.first = left;
        node.right = right;
        node.count = 0;
        at
    }

    fn hits_box(node: &Node, o: Vec3, inv: Vec3, tmax: f32) -> bool {
        let a = (node.lo - o) * inv;
        let b = (node.hi - o) * inv;
        let near = a.min(b).max_element();
        let far = a.max(b).min_element();
        far >= near.max(0.0) && near <= tmax
    }

    /// Moller-Trumbore, two-sided: the distance along `d` (unit length), if in (0, tmax).
    fn hit_tri(t: &Tri, o: Vec3, d: Vec3, tmax: f32) -> Option<f32> {
        let e1 = t.p[1] - t.p[0];
        let e2 = t.p[2] - t.p[0];
        let h = d.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let s = o - t.p[0];
        let u = s.dot(h) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = d.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let dist = e2.dot(q) * inv;
        (dist > 1e-5 && dist < tmax).then_some(dist)
    }

    /// The nearest triangle along the unit ray `o + t d`, closer than `tmax`.
    pub fn closest(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<Hit> {
        self.walk(o, d, tmax, false)
    }

    /// Whether anything lies along the unit ray closer than `tmax`.
    pub fn occluded(&self, o: Vec3, d: Vec3, tmax: f32) -> bool {
        self.walk(o, d, tmax, true).is_some()
    }

    fn walk(&self, o: Vec3, d: Vec3, tmax: f32, any: bool) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = Vec3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut best: Option<Hit> = None;
        let mut limit = tmax;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if !Self::hits_box(node, o, inv, limit) {
                continue;
            }
            if node.count > 0 {
                for k in node.first..node.first + node.count {
                    let i = self.order[k as usize] as usize;
                    if let Some(t) = Self::hit_tri(&self.tris[i], o, d, limit) {
                        if any {
                            return Some(Hit { t, tri: i });
                        }
                        limit = t;
                        best = Some(Hit { t, tri: i });
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.right;
                stack[top + 1] = node.first;
                top += 2;
            }
        }
        best
    }
}
