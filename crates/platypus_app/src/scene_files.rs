// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Scene and prefab files read off the game thread (`M11-ASY-11`): `loadSceneAsync`,
//! `Prefab.load` and `DataAssets.load` ask for a file, a worker reads it, and the frame that finds
//! it read builds the scene or prefab (that part needs the game thread). Scenes finish in the
//! order they were asked for, so two single-mode loads end on the later one whatever the disk
//! did; prefabs finish as they come. Screenshot, bench and headless runs wait for every read
//! (`world_view::loads::blocking`), so a run gives the same frames every time.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use platypus_jobs::Background;

type Text = Result<String, String>;

/// A request and the file's text: (request id, path, text).
pub type Read = (u64, String, Text);

#[derive(Default)]
pub struct SceneFiles {
    tasks: Background<(u64, Text)>,
    /// Requests whose file is being read or has been read.
    started: HashSet<u64>,
    /// Files read, waiting for their turn.
    done: HashMap<u64, Text>,
}

impl SceneFiles {
    /// Starts reading the requests' files (once each) and gives back the scene and prefab files
    /// that are ready: scenes in request order, a scene waiting for those asked before it.
    /// `wait`: reads every file before returning.
    pub fn poll(
        &mut self,
        root: Option<&Path>,
        scenes: &[(u64, String)],
        prefabs: &[(u64, String)],
        wait: bool,
    ) -> (Vec<Read>, Vec<Read>) {
        // Requests that went away (a reset) are forgotten.
        let asked: HashSet<u64> = scenes.iter().chain(prefabs).map(|r| r.0).collect();
        self.started.retain(|id| asked.contains(id));
        self.done.retain(|id, _| asked.contains(id));
        for (id, path) in scenes.iter().chain(prefabs) {
            if self.started.insert(*id) {
                self.start(*id, root.map(Path::to_path_buf), path.clone());
            }
        }
        let finished = if wait {
            self.tasks.wait_all()
        } else {
            self.tasks.take_finished()
        };
        for (_, result) in finished {
            match result {
                Ok((id, text)) => {
                    self.done.insert(id, text);
                }
                Err(e) => tracing::warn!(target: "assets", "a scene file read failed: {e}"),
            }
        }
        let mut scene_reads = Vec::new();
        for (id, path) in scenes {
            let Some(text) = self.done.remove(id) else {
                break;
            };
            scene_reads.push((*id, path.clone(), text));
        }
        let mut prefab_reads = Vec::new();
        for (id, path) in prefabs {
            if let Some(text) = self.done.remove(id) {
                prefab_reads.push((*id, path.clone(), text));
            }
        }
        (scene_reads, prefab_reads)
    }

    fn start(&mut self, id: u64, root: Option<PathBuf>, path: String) {
        // The asset file system may be this thread's own (a test's): the worker uses it too.
        let fs = platypus_core::asset_fs();
        self.tasks.spawn(move || {
            let Some(root) = root else {
                return (id, Err("no asset folder".to_string()));
            };
            let read = || platypus_core::read_asset_string(&root, &path);
            let text = fs
                .map_or_else(read, |fs| platypus_core::with_asset_fs(fs, read))
                .map_err(|e| e.to_string());
            (id, text)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("platypus-scene-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.scene"), "A").unwrap();
        std::fs::write(dir.join("b.scene"), "B").unwrap();
        std::fs::write(dir.join("p.prefab"), "P").unwrap();
        dir
    }

    // M11-ASY-11
    #[test]
    fn scene_files_come_back_in_request_order_and_each_is_read_once() {
        let dir = folder();
        let mut files = SceneFiles::default();
        let scenes = vec![
            (1, "a.scene".to_string()),
            (2, "b.scene".to_string()),
            (3, "none.scene".to_string()),
        ];
        let prefabs = vec![(4, "p.prefab".to_string())];
        let (s, p) = files.poll(Some(&dir), &scenes, &prefabs, true);
        let got: Vec<(u64, Result<String, String>)> =
            s.into_iter().map(|(i, _, t)| (i, t)).collect();
        assert_eq!(got[0], (1, Ok("A".into())));
        assert_eq!(got[1], (2, Ok("B".into())));
        assert!(got[2].1.is_err(), "a missing file is an error, in its turn");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].2, Ok("P".into()));
        // Still asked for (the manager drops a request when it finishes): not read again.
        let (s, p) = files.poll(Some(&dir), &scenes, &prefabs, true);
        assert!(s.is_empty() && p.is_empty());
        // A scene waits for the one asked before it.
        let mut files = SceneFiles::default();
        files.started.insert(5);
        let (s, _) = files.poll(
            Some(&dir),
            &[(5, "a.scene".into()), (6, "b.scene".into())],
            &[],
            true,
        );
        assert!(s.is_empty(), "scene 6 waits for scene 5, still being read");
        files.done.insert(5, Ok("A".into()));
        let (s, _) = files.poll(
            Some(&dir),
            &[(5, "a.scene".into()), (6, "b.scene".into())],
            &[],
            true,
        );
        assert_eq!(s.iter().map(|r| r.0).collect::<Vec<_>>(), [5, 6]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
