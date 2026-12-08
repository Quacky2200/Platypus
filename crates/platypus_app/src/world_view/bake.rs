// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The lighting bake as the app runs it: scripts ask through `Lightmapping`
//! (`platypus_engine_api::lightmapping`), this gathers the scene's triangles and baked
//! lights, runs `platypus_bake` on a thread and keeps the result for the renderer
//! (`WorldViews::baked`). Design: docs/baking.md.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use platypus_bake::{BakeKind, BakeLight, Baked, Settings, Tri};
use platypus_core::glam::{Mat4, Vec3};
use platypus_engine_api::lightmapping::{self, BakeSettings, Request, Status};
use platypus_render::world::baked::{self, BakedLighting};
use platypus_render::{LightKind, PRIMITIVE_BASE, PRIMITIVES, primitive};
use platypus_scene::ScriptScene;

use super::WorldViews;

/// A bake running on its own thread.
pub(super) struct BakeJob {
    /// The share done, in millionths.
    progress: Arc<AtomicU32>,
    result: Receiver<Result<Baked, String>>,
}

/// What a bake works from.
pub(crate) struct BakeInputs {
    pub tris: Vec<Tri>,
    pub lights: Vec<BakeLight>,
    /// The sky light rays that leave the scene see.
    pub sky: [f32; 3],
}

impl WorldViews {
    /// Takes the scripts' `Lightmapping` request, starts or clears the bake, and reports a
    /// running one's progress and result. Called once a frame.
    pub(crate) fn pump_bake(&mut self, scene: &ScriptScene) {
        match lightmapping::take_request() {
            Some(Request::Bake(settings)) => self.start_bake(scene, &settings),
            Some(Request::Clear) => {
                // Dropping the job's receiver lets its thread finish unheard.
                self.bake_job = None;
                self.baked = None;
                lightmapping::set_status(Status::Idle);
            }
            None => {}
        }
        let Some(job) = &self.bake_job else {
            return;
        };
        match job.result.try_recv() {
            Ok(Ok(grid)) if !baked::fits(&grid) => {
                self.bake_job = None;
                lightmapping::set_status(Status::Failed(format!(
                    "{} probes across is too wide for a texture: raise the spacing",
                    grid.dims[0]
                )));
            }
            Ok(Ok(grid)) => {
                self.bake_job = None;
                self.bake_serial += 1;
                self.baked = Some(BakedLighting {
                    id: self.bake_serial,
                    data: Arc::new(grid),
                });
                lightmapping::set_status(Status::Baked);
            }
            Ok(Err(why)) => {
                self.bake_job = None;
                lightmapping::set_status(Status::Failed(why));
            }
            Err(TryRecvError::Empty) => {
                let p = job.progress.load(Ordering::Relaxed) as f32 / 1e6;
                lightmapping::set_status(Status::Running(p));
            }
            Err(TryRecvError::Disconnected) => {
                self.bake_job = None;
                lightmapping::set_status(Status::Failed("the bake thread stopped".into()));
            }
        }
    }

    fn start_bake(&mut self, scene: &ScriptScene, s: &BakeSettings) {
        let inputs = self.bake_inputs(scene);
        let v = |p: platypus_math::V3| Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        let settings = Settings {
            min: v(s.min),
            max: v(s.max),
            spacing: s.spacing as f32,
            samples: s.samples,
            bounces: s.bounces,
            sky: inputs.sky,
            threads: 0,
        };
        let progress = Arc::new(AtomicU32::new(0));
        let (tx, result) = std::sync::mpsc::channel();
        let seen = Arc::clone(&progress);
        let spawned = std::thread::Builder::new()
            .name("bake".into())
            .spawn(move || {
                let report =
                    |p: f32| seen.store((p.clamp(0.0, 1.0) * 1e6) as u32, Ordering::Relaxed);
                let done = platypus_bake::bake(inputs.tris, &inputs.lights, &settings, &report)
                    .map_err(|e| e.to_string());
                let _ = tx.send(done);
            });
        match spawned {
            Ok(_) => {
                self.bake_job = Some(BakeJob { progress, result });
                lightmapping::set_status(Status::Running(0.0));
            }
            Err(e) => lightmapping::set_status(Status::Failed(format!("no bake thread: {e}"))),
        }
    }

    /// The triangles of every active `contributeGi` MeshRenderer, in the world, and the
    /// baked lights.
    pub(crate) fn bake_inputs(&self, scene: &ScriptScene) -> BakeInputs {
        let world = |o| scene.object(o).map(|id| scene.scene.world_matrix(id));
        let mut tris = Vec::new();
        for r in self.renderers.values() {
            if !r.contribute_gi || !scene.active(r.object) {
                continue;
            }
            let Some(model) = world(r.object).map(Mat4::from) else {
                continue;
            };
            let data = if r.mesh >= PRIMITIVE_BASE {
                PRIMITIVES
                    .get((r.mesh - PRIMITIVE_BASE) as usize)
                    .and_then(|name| primitive(name))
            } else {
                self.mesh_data.get(&r.mesh).cloned()
            };
            let Some(data) = data else {
                continue;
            };
            let albedo = [0, 1, 2].map(|i| r.color[i] * (1.0 - r.metallic));
            let at = |i: u32| model.transform_point3(Vec3::from(data.positions[i as usize]));
            for t in data.indices.as_chunks::<3>().0 {
                tris.push(Tri {
                    p: [at(t[0]), at(t[1]), at(t[2])],
                    albedo,
                    emission: r.emission,
                });
            }
        }
        let lights = self
            .lights
            .values()
            .filter(|l| l.baked && scene.active(l.object))
            .filter_map(|l| {
                let (_, rotation, position) = world(l.object)?.to_scale_rotation_translation();
                let direction = rotation * Vec3::NEG_Z;
                let cone = |inner: f32, outer: f32| BakeKind::Spot {
                    position,
                    direction,
                    range: l.range,
                    cos_inner: (inner.min(outer).to_radians() / 2.0).cos(),
                    cos_outer: (outer.to_radians() / 2.0).cos(),
                };
                let kind = match l.kind {
                    LightKind::Directional => BakeKind::Directional { direction },
                    LightKind::Point => BakeKind::Point {
                        position,
                        range: l.range,
                    },
                    LightKind::Spot {
                        inner_degrees,
                        outer_degrees,
                    }
                    // A pyramid bakes as the cone round it.
                    | LightKind::Pyramid {
                        inner_degrees,
                        outer_degrees,
                        ..
                    } => cone(inner_degrees, outer_degrees),
                    // An area, tube or disc light bakes as a point at its centre.
                    LightKind::Area { .. } | LightKind::Tube { .. } | LightKind::Disc { .. } => BakeKind::Point {
                        position,
                        range: l.range,
                    },
                };
                Some(BakeLight {
                    kind,
                    color: l.color,
                })
            })
            .collect();
        BakeInputs {
            tris,
            lights,
            sky: self.ambient,
        }
    }
}
