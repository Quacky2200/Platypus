// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Grass` (`M11-GRS-*`): tufts of blades scattered over the ground, merged into a mesh per chunk.
//! It is TypeScript (`grass_facade.ts`, compiled with a game that uses it) over `Mesh.createFlat`
//! and a cut-out `Material` on the engine's shader `builtin:grass` (`platypus_render`'s
//! `world/builtin/grass.wgsl`: wind, root-to-tip colour, a distance fade). `Grass.scatter` places
//! other things the same way.

use ts_api::ts_api;

/// The facade's anchor (it calls no natives).
#[ts_api(namespace = "GrassCore", facade = "grass_facade.ts")]
pub mod grass_core_api {
    /// The facade's version.
    #[hidden]
    pub fn version() -> f64 {
        1.0
    }
}
