// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Terrain` (`M11-TER-*`): ground from a grid of heights. It is TypeScript (`terrain_facade.ts`,
//! compiled with a game that uses it): a mesh made from the heights, a `MeshCollider` of the same
//! triangles and a `Material` on the engine's shader `builtin:terrain` (`platypus_render`'s
//! `world/builtin/terrain.wgsl`: sand, grass, rock and snow by height and slope).

use ts_api::ts_api;

/// The facade's anchor (it calls no natives).
#[ts_api(namespace = "TerrainCore", facade = "terrain_facade.ts")]
pub mod terrain_core_api {
    /// The facade's version.
    #[hidden]
    pub fn version() -> f64 {
        1.0
    }
}
