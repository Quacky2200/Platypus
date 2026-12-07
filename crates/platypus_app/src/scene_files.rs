// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Scene and prefab files read off the game thread (`M11-ASY-11`): `loadSceneAsync`,
//! `Prefab.load` and `DataAssets.load` ask for a file, a worker reads it, and the frame that finds
//! it read builds the scene or prefab (that part needs the game thread). Scenes finish in the
//! order they were asked for, so two single-mode loads end on the later one whatever the disk
//! did; prefabs finish as they come. Screenshot, bench and headless runs wait for every read
//! (`world_view::loads::blocking`), so a run gives the same frames every time.
//!
//! The worker parses the JSON too (`M11-ASY-12`): a large scene's parse doesn't stall the frame
//! that builds it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use platypus_jobs::Background;
use serde_json::Value;

type Text = Result<Value, String>;

/// A request and the file's parsed data: (request id, path, data).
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
        let kinds = scenes
            .iter()
            .map(|r| (r, "a scene"))
            .chain(prefabs.iter().map(|r| (r, "prefab data")));
        for ((id, path), what) in kinds {
            if self.started.insert(*id) {
                self.start(*id, root.map(Path::to_path_buf), path.clone(), what);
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

    /// `what` names the file in a parse error ("not a scene: ..."), as the game thread's own
    /// parse would.
    fn start(&mut self, id: u64, root: Option<PathBuf>, path: String, what: &'static str) {
        // The asset file system may be this thread's own (a test's): the worker uses it too.
        let fs = platypus_core::asset_fs();
        self.tasks.spawn(move || {
            let Some(root) = root else {
                return (id, Err("no asset folder".to_string()));
            };
            let read = || platypus_core::read_asset_string(&root, &path);
            let data = fs
                .map_or_else(read, |fs| platypus_core::with_asset_fs(fs, read))
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    serde_json::from_str(&text).map_err(|e| format!("not {what}: {e}"))
                });
            (id, data)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("platypus-scene-files-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.scene"), r#""A""#).unwrap();
        std::fs::write(dir.join("b.scene"), r#""B""#).unwrap();
        std::fs::write(dir.join("p.prefab"), r#""P""#).unwrap();
        std::fs::write(dir.join("bad.scene"), "{ not json").unwrap();
        dir
    }

    fn s(v: &str) -> Text {
        Ok(Value::String(v.into()))
    }

    // M11-ASY-12
    #[test]
    fn scene_files_are_parsed_on_the_worker_and_a_bad_one_fails_in_its_turn() {
        let dir = folder("parse");
        let mut files = SceneFiles::default();
        let scenes = vec![(1, "bad.scene".to_string()), (2, "a.scene".to_string())];
        let (got, _) = files.poll(Some(&dir), &scenes, &[], true);
        let e = got[0].2.as_ref().unwrap_err();
        assert!(e.starts_with("not a scene: "), "{e}");
        assert_eq!(got[1].2, s("A"), "parsed, not text");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // M11-ASY-11
    #[test]
    fn scene_files_come_back_in_request_order_and_each_is_read_once() {
        let dir = folder("order");
        let mut files = SceneFiles::default();
        let scenes = vec![
            (1, "a.scene".to_string()),
            (2, "b.scene".to_string()),
            (3, "none.scene".to_string()),
        ];
        let prefabs = vec![(4, "p.prefab".to_string())];
        let (s, p) = files.poll(Some(&dir), &scenes, &prefabs, true);
        let got: Vec<(u64, Text)> = s.into_iter().map(|(i, _, t)| (i, t)).collect();
        assert_eq!(got[0], (1, self::s("A")));
        assert_eq!(got[1], (2, self::s("B")));
        assert!(got[2].1.is_err(), "a missing file is an error, in its turn");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].2, self::s("P"));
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
        files.done.insert(5, self::s("A"));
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
