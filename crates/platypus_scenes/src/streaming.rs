// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `SceneStreaming`: world streaming (`M11-STR-*`). The world is cut into cells, each a scene
//! file covering a rectangle of the ground (x / z). Each frame the game says where the focus is
//! (`update(x, z)`, the camera or the player); cells whose rectangle comes within
//! `loadDistance` are loaded additively (`loadSceneAsync`, read on the pool), nearest first and
//! at most `maxLoading` at a time, and cells farther than `unloadDistance` are unloaded. The gap
//! between the two distances keeps a cell at the edge from loading and unloading every step.
//!
//! A cell that comes into range while loading stays; one that leaves range while loading is
//! unloaded when it arrives. A cell whose file fails is left alone until `clear()`.

use std::cell::RefCell;

use ts_api::callback::HandleArg;
use ts_api::{Callback, ts_api};

use crate::manager::{self, SceneRef};

#[derive(Clone, Copy, Debug, PartialEq)]
enum CellState {
    Out,
    /// Its file is being read and built; `keep`: still wanted when it arrives.
    Loading {
        keep: bool,
    },
    In(u32),
    Failed,
}

struct Cell {
    path: String,
    min: [f64; 2],
    max: [f64; 2],
    /// A tile: the file is built around its own origin and placed at the cell's corner, so one
    /// file can fill many cells.
    tile: bool,
    state: CellState,
}

impl Cell {
    /// The distance on the ground from `p` to the cell's rectangle (0 inside).
    fn distance(&self, p: [f64; 2]) -> f64 {
        let dx = (self.min[0] - p[0]).max(p[0] - self.max[0]).max(0.0);
        let dz = (self.min[1] - p[1]).max(p[1] - self.max[1]).max(0.0);
        dx.hypot(dz)
    }
}

struct State {
    cells: Vec<Cell>,
    load_distance: f64,
    unload_distance: f64,
    max_loading: usize,
    /// Bumped by `clear` / `reset`: loads asked for before then are dropped when they arrive.
    generation: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            cells: Vec::new(),
            load_distance: 50.0,
            unload_distance: 70.0,
            max_loading: 2,
            generation: 0,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every cell (the scenes themselves go with the manager's reset).
pub fn reset() {
    st(|s| {
        let generation = s.generation + 1;
        *s = State {
            generation,
            ..State::default()
        };
    });
}

/// Adds a cell: the scene file at `path` covering `x`..`x + width`, `z`..`z + depth`; a `tile`'s
/// objects are moved by (`x`, `z`) when it loads.
pub fn add_cell(path: &str, x: f64, z: f64, width: f64, depth: f64, tile: bool) -> usize {
    st(|s| {
        s.cells.push(Cell {
            path: path.to_owned(),
            min: [x.min(x + width), z.min(z + depth)],
            max: [x.max(x + width), z.max(z + depth)],
            tile,
            state: CellState::Out,
        });
        s.cells.len() - 1
    })
}

/// Moves a tile's top objects to its cell's corner (before their `onStart`, which runs after
/// the load's listeners).
fn place_tile(scene: u32, corner: [f64; 2]) {
    let offset = glam::Vec3::new(corner[0] as f32, 0.0, corner[1] as f32);
    let roots = manager::roots(scene);
    crate::data::sc(|s| {
        for r in roots {
            if let Some(mut t) = s.local(r) {
                t.position += offset;
                s.set_local(r, t);
            }
        }
    });
}

/// Unloads every streamed cell and forgets them.
pub fn clear() {
    let loaded: Vec<u32> = st(|s| {
        s.generation += 1;
        let loaded = s
            .cells
            .iter()
            .filter_map(|c| match c.state {
                CellState::In(h) => Some(h),
                _ => None,
            })
            .collect();
        s.cells.clear();
        loaded
    });
    for h in loaded {
        manager::unload_scene(h);
    }
}

/// Moves the focus to (`x`, `z`): loads the cells that came within range, unloads the ones
/// that left it.
pub fn update(x: f64, z: f64) {
    let p = [x, z];
    let (to_unload, to_load, generation) = st(|s| {
        let mut to_unload = Vec::new();
        let mut wanted: Vec<(f64, usize)> = Vec::new();
        let mut loading = 0;
        let (near, far) = (s.load_distance, s.unload_distance.max(s.load_distance));
        for (i, c) in s.cells.iter_mut().enumerate() {
            let d = c.distance(p);
            match c.state {
                CellState::Out if d <= near => wanted.push((d, i)),
                CellState::In(h) if d > far => {
                    c.state = CellState::Out;
                    to_unload.push(h);
                }
                CellState::Loading { .. } => {
                    loading += 1;
                    // Kept while within the unload distance, as a loaded cell would be.
                    c.state = CellState::Loading { keep: d <= far };
                }
                _ => {}
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = s.max_loading.max(1).saturating_sub(loading);
        let to_load: Vec<(usize, String)> = wanted
            .into_iter()
            .take(free)
            .map(|(_, i)| {
                s.cells[i].state = CellState::Loading { keep: true };
                (i, s.cells[i].path.clone())
            })
            .collect();
        (to_unload, to_load, s.generation)
    });
    for h in to_unload {
        manager::unload_scene(h);
    }
    for (i, path) in to_load {
        let done = Callback::from_fn(move |(scene,): (HandleArg<SceneRef>,)| {
            arrived(generation, i, Some(scene.0.0));
        });
        let failed = Callback::from_fn(move |(e,): (String,)| {
            crate::warn(format!("SceneStreaming: {e}"));
            arrived(generation, i, None);
        });
        manager::load_scene_promise(&path, true, done, failed);
    }
}

/// A cell's scene arrived (`None`: its file failed).
fn arrived(generation: u32, index: usize, scene: Option<u32>) {
    let mut tile = None;
    let unload = st(|s| {
        let stale = s.generation != generation;
        let cell = s.cells.get_mut(index).filter(|_| !stale);
        match (cell, scene) {
            (Some(c), Some(h)) if c.state == (CellState::Loading { keep: true }) => {
                c.state = CellState::In(h);
                if c.tile {
                    tile = Some((h, c.min));
                }
                None
            }
            (Some(c), None) => {
                c.state = CellState::Failed;
                None
            }
            (Some(c), Some(h)) => {
                c.state = CellState::Out;
                Some(h)
            }
            // Cleared meanwhile: the scene is not anyone's.
            (None, h) => h,
        }
    });
    if let Some(h) = unload {
        manager::unload_scene(h);
    }
    if let Some((h, corner)) = tile {
        place_tile(h, corner);
    }
}

fn count(f: impl Fn(&CellState) -> bool) -> usize {
    st(|s| s.cells.iter().filter(|c| f(&c.state)).count())
}

/// The paths of the loaded cells, in the order they were added.
pub fn loaded() -> Vec<String> {
    st(|s| {
        s.cells
            .iter()
            .filter(|c| matches!(c.state, CellState::In(_)))
            .map(|c| c.path.clone())
            .collect()
    })
}

/// Streams the world in cells around a focus point: `SceneStreaming.addGrid("cells/cell_{x}_{z}.scene.json", 32, 8, 8)`,
/// then `SceneStreaming.update(camera.x, camera.z)` each frame. See docs/scene-and-objects.md, "World streaming".
#[ts_api(namespace = "SceneStreaming")]
pub mod scene_streaming_api {
    /// Adds a cell: the scene file at `path` covers the ground from (`x`, `z`) to
    /// (`x + width`, `z + depth`). Returns its index.
    pub fn add_cell(path: &str, x: f64, z: f64, width: f64, depth: f64) -> f64 {
        super::add_cell(path, x, z, width, depth, false) as f64
    }

    /// Adds a tile: a cell whose scene file is built around its own origin and placed at
    /// (`x`, `z`) when it loads, so one file can fill many cells (a tile's components can vary
    /// what they build by where they find themselves in `onStart`). Returns its index.
    pub fn add_tile(path: &str, x: f64, z: f64, width: f64, depth: f64) -> f64 {
        super::add_cell(path, x, z, width, depth, true) as f64
    }

    /// Adds a grid of `columns` x `rows` cells of `size` metres from (`originX`, `originZ`),
    /// the path of each from `pattern` with `{x}` and `{z}` replaced by its column and row.
    /// Cells whose file the game doesn't have are left out; returns how many were added.
    #[optional(origin_x, origin_z)]
    pub fn add_grid(
        pattern: &str,
        size: f64,
        columns: f64,
        rows: f64,
        origin_x: f64,
        origin_z: f64,
    ) -> f64 {
        let mut added = 0;
        for col in 0..columns.max(0.0) as u32 {
            for row in 0..rows.max(0.0) as u32 {
                let path = pattern
                    .replace("{x}", &col.to_string())
                    .replace("{z}", &row.to_string());
                if platypus_engine_api::assets::assets_api::exists(&path) {
                    let (x, z) = (
                        origin_x + f64::from(col) * size,
                        origin_z + f64::from(row) * size,
                    );
                    super::add_cell(&path, x, z, size, size, false);
                    added += 1;
                }
            }
        }
        f64::from(added)
    }

    /// Moves the focus (the camera or the player, on the ground) and loads or unloads cells.
    /// Call it every frame.
    pub fn update(x: f64, z: f64) {
        super::update(x, z);
    }

    /// Unloads every streamed cell and forgets them.
    pub fn clear() {
        super::clear();
    }

    /// Cells added.
    #[property]
    pub fn cell_count() -> f64 {
        super::count(|_| true) as f64
    }

    /// Cells loaded.
    #[property]
    pub fn loaded_count() -> f64 {
        super::count(|c| matches!(c, super::CellState::In(_))) as f64
    }

    /// Cells being read and built.
    #[property]
    pub fn loading_count() -> f64 {
        super::count(|c| matches!(c, super::CellState::Loading { .. })) as f64
    }

    /// The paths of the loaded cells.
    pub fn loaded() -> Vec<String> {
        super::loaded()
    }

    /// Cells whose rectangle comes this close to the focus load (metres, 50 unless set).
    #[property]
    pub fn load_distance() -> f64 {
        super::st(|s| s.load_distance)
    }

    pub fn set_load_distance(metres: f64) {
        super::st(|s| s.load_distance = metres.max(0.0));
    }

    /// Loaded cells farther than this unload (metres, 70 unless set; never below `loadDistance`).
    #[property]
    pub fn unload_distance() -> f64 {
        super::st(|s| s.unload_distance)
    }

    pub fn set_unload_distance(metres: f64) {
        super::st(|s| s.unload_distance = metres.max(0.0));
    }

    /// Cells read and built at once (2 unless set): more fill the view sooner, fewer keep
    /// frames steadier.
    #[property]
    pub fn max_loading() -> f64 {
        super::st(|s| s.max_loading as f64)
    }

    pub fn set_max_loading(n: f64) {
        super::st(|s| s.max_loading = n.max(1.0) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(name: &str) -> String {
        format!(
            r#"{{"format":"platypus.scene","version":1,"name":"{name}","objects":[{{"id":1,"name":"{name} ground","components":[]}}]}}"#
        )
    }

    /// Answers the scene requests the host would read, each with its cell's text.
    fn read_files() -> usize {
        let requests = manager::take_load_requests();
        for (id, path) in &requests {
            manager::finish_load(*id, &cell(path)).unwrap();
        }
        requests.len()
    }

    // M11-STR-01
    #[test]
    fn cells_load_near_the_focus_nearest_first_and_unload_past_the_far_distance() {
        manager::reset();
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        // A row of five 10 m cells along x.
        for i in 0..5 {
            add_cell(
                &format!("c{i}"),
                f64::from(i) * 10.0,
                0.0,
                10.0,
                10.0,
                false,
            );
        }
        st(|s| {
            s.load_distance = 5.0;
            s.unload_distance = 15.0;
            s.max_loading = 1;
        });
        update(15.0, 5.0);
        // One at a time: the cell under the focus first.
        assert_eq!(
            manager::take_load_requests()
                .iter()
                .map(|r| r.1.as_str())
                .collect::<Vec<_>>(),
            ["c1"]
        );
        update(15.0, 5.0);
        assert_eq!(
            manager::take_load_requests().len(),
            1,
            "still one in flight"
        );
        assert_eq!(read_files(), 1);
        update(15.0, 5.0);
        assert_eq!(read_files(), 1);
        update(15.0, 5.0);
        assert_eq!(read_files(), 1);
        assert_eq!(loaded(), ["c0", "c1", "c2"]);
        assert_eq!(manager::scene_count(), 4, "the main scene and three cells");

        // Moving right: c3 comes within 5 m; c0 is 15 m away, not past the unload distance yet.
        update(25.0, 5.0);
        assert_eq!(read_files(), 1);
        assert_eq!(loaded(), ["c0", "c1", "c2", "c3"]);
        // Farther: c0 goes past 15 m and unloads (its objects with it).
        update(35.0, 5.0);
        read_files();
        update(35.0, 5.0);
        read_files();
        assert!(!loaded().contains(&"c0".to_owned()));
        let names: Vec<String> = crate::data::sc(|s| {
            s.roots()
                .iter()
                .filter_map(|&o| s.name(o).map(str::to_owned))
                .collect()
        })
        .unwrap();
        assert!(
            !names.contains(&"c0 ground".to_owned()) && names.contains(&"c4 ground".to_owned())
        );
    }

    // M11-STR-03
    #[test]
    fn tiles_sharing_one_file_each_get_their_own_scene_at_their_own_corner() {
        manager::reset();
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        add_cell("tile", 0.0, 0.0, 10.0, 10.0, true);
        add_cell("tile", 10.0, 0.0, 10.0, 10.0, true);
        update(10.0, 5.0);
        // Both in flight at once, for the same file.
        assert_eq!(read_files(), 2);
        assert_eq!(loaded(), ["tile", "tile"]);
        assert_eq!(manager::scene_count(), 3);
        let mut xs: Vec<f32> = crate::data::sc(|s| {
            s.roots()
                .iter()
                .filter(|&&o| s.name(o) == Some("tile ground"))
                .map(|&o| s.local(o).unwrap().position.x)
                .collect()
        })
        .unwrap();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs, [0.0, 10.0]);
        clear();
        assert_eq!(manager::scene_count(), 1, "nothing left behind");
    }

    // M11-STR-02
    #[test]
    fn a_cell_left_behind_while_loading_unloads_when_it_arrives_and_clear_drops_everything() {
        manager::reset();
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        add_cell("near", 0.0, 0.0, 10.0, 10.0, false);
        add_cell("far", 100.0, 0.0, 10.0, 10.0, true);
        update(5.0, 5.0);
        // The focus jumps away before the file is read.
        update(500.0, 5.0);
        assert_eq!(read_files(), 1);
        assert!(loaded().is_empty(), "arrived unwanted: unloaded");
        assert_eq!(manager::scene_count(), 1);
        update(105.0, 5.0);
        read_files();
        assert_eq!(loaded(), ["far"]);
        // "far" is a tile: its objects moved to the cell's corner.
        let x = crate::data::sc(|s| {
            let ground = s.find("far ground").unwrap();
            s.local(ground).unwrap().position.x
        });
        assert_eq!(x, Some(100.0));
        // A failed file is left alone, not asked for again every frame.
        add_cell("missing", 120.0, 0.0, 10.0, 10.0, false);
        update(115.0, 5.0);
        let (id, _) = manager::take_load_requests()[0].clone();
        manager::fail_load(id, "not found");
        update(115.0, 5.0);
        assert!(manager::take_load_requests().is_empty());
        clear();
        assert!(loaded().is_empty());
        assert_eq!(manager::scene_count(), 1);
        let _ = crate::take_warnings();
    }
}
