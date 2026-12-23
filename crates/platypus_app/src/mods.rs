// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Content mods on the host's side (`M11-MOD-*`, the script API is `platypus_engine_api::mods`):
//! the folders of the game's `mods/` folder (its asset root's), each a mod laid over the game's
//! assets, and any a script adds (a Workshop item's). The enabled ones are mounted over the base
//! file system in order, so a path a mod has is read from it; the ids the player turned off are
//! kept in `PlayerPrefs` (`DISABLED_KEY`). A change makes a new file system, which the app installs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use platypus_engine_api::mods::{DISABLED_KEY, ModInfo, ModRequest};
use platypus_pack::{DirSource, Vfs};

pub struct Mods {
    /// The game's own assets, without mods.
    base: Vfs,
    list: Vec<ModInfo>,
}

/// A mod folder's `mod.json`: name, version, description and script, the folder's name when
/// there is no name.
fn read_info(id: &str, folder: &Path, enabled: bool) -> ModInfo {
    let json: serde_json::Value = std::fs::read_to_string(folder.join("mod.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let text = |k: &str| {
        json.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let name = text("name");
    ModInfo {
        id: id.to_owned(),
        name: if name.is_empty() { id.to_owned() } else { name },
        version: text("version"),
        description: text("description"),
        folder: folder.display().to_string(),
        enabled,
        script: text("script"),
        script_status: String::new(),
    }
}

impl Mods {
    /// The mods of `<asset_root>/mods/`, by folder name, the ones in `disabled` (the saved list)
    /// off.
    pub fn scan(base: &Vfs, asset_root: &Path, disabled: Option<&serde_json::Value>) -> Mods {
        let off: Vec<String> = disabled
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| Some(v.to_string()))
            })
            .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
            .unwrap_or_default();
        let mut folders: Vec<(String, PathBuf)> = std::fs::read_dir(asset_root.join("mods"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .collect();
        folders.sort();
        let list = folders
            .into_iter()
            .map(|(id, folder)| {
                let enabled = !off.contains(&id);
                read_info(&id, &folder, enabled)
            })
            .collect();
        let mods = Mods {
            base: base.clone(),
            list,
        };
        platypus_engine_api::mods::set_list(mods.list.clone());
        for m in mods.list.iter().filter(|m| m.enabled) {
            tracing::info!("mod {} ({})", m.name, m.folder);
        }
        mods
    }

    /// The base file system with the enabled mods mounted over it, in order.
    pub fn vfs(&self) -> Vfs {
        let mut vfs = self.base.clone();
        for m in self.list.iter().filter(|m| m.enabled) {
            vfs.mount(Arc::new(DirSource::new(Path::new(&m.folder))));
        }
        vfs
    }

    /// Applies what scripts asked; a new file system when the mounted set changed (the disabled
    /// list is saved to `PlayerPrefs` then).
    pub fn update(&mut self) -> Option<Vfs> {
        let requests = platypus_engine_api::mods::take_requests();
        if requests.is_empty() {
            return None;
        }
        let before: Vec<(String, bool)> = self
            .list
            .iter()
            .map(|m| (m.id.clone(), m.enabled))
            .collect();
        for r in requests {
            match r {
                ModRequest::SetEnabled(id, on) => {
                    if let Some(m) = self.list.iter_mut().find(|m| m.id == id) {
                        m.enabled = on;
                    }
                }
                ModRequest::AddFolder { id, folder } => {
                    let path = PathBuf::from(&folder);
                    if !path.is_dir() || self.list.iter().any(|m| m.id == id) {
                        continue;
                    }
                    let off = platypus_engine_api::prefs::json(DISABLED_KEY)
                        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
                        .unwrap_or_default();
                    let enabled = !off.contains(&id);
                    self.list.push(read_info(&id, &path, enabled));
                }
            }
        }
        let after: Vec<(String, bool)> = self
            .list
            .iter()
            .map(|m| (m.id.clone(), m.enabled))
            .collect();
        platypus_engine_api::mods::set_list(self.list.clone());
        if before == after {
            return None;
        }
        let off: Vec<&str> = self
            .list
            .iter()
            .filter(|m| !m.enabled)
            .map(|m| m.id.as_str())
            .collect();
        platypus_engine_api::prefs::set_json(DISABLED_KEY, &serde_json::json!(off).to_string());
        Some(self.vfs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-MOD-02
    #[test]
    fn a_mods_files_are_read_over_the_games_and_turning_it_off_restores_them() {
        let root = std::env::temp_dir().join(format!("platypus_mods_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::create_dir_all(root.join("mods/a-skins/assets")).unwrap();
        std::fs::create_dir_all(root.join("mods/b-level/assets")).unwrap();
        std::fs::write(root.join("assets/hero.txt"), "game").unwrap();
        std::fs::write(root.join("assets/tree.txt"), "game").unwrap();
        std::fs::write(root.join("mods/a-skins/assets/hero.txt"), "skin").unwrap();
        std::fs::write(
            root.join("mods/a-skins/mod.json"),
            r#"{"name":"Skins","version":"2"}"#,
        )
        .unwrap();
        std::fs::write(root.join("mods/b-level/assets/hero.txt"), "level").unwrap();
        std::fs::write(root.join("mods/b-level/assets/new.txt"), "added").unwrap();
        platypus_engine_api::mods::reset();
        platypus_engine_api::prefs::reset();
        let base = Vfs::dir(&root);
        let disabled = serde_json::json!("[\"b-level\"]");
        let mut mods = Mods::scan(&base, &root, Some(&disabled));
        let read = |v: &Vfs, p: &str| v.read_to_string(p).unwrap_or_default();
        let vfs = mods.vfs();
        assert_eq!(read(&vfs, "assets/hero.txt"), "skin", "the mod's file wins");
        assert_eq!(
            read(&vfs, "assets/tree.txt"),
            "game",
            "the rest is the game's"
        );
        assert!(!vfs.exists("assets/new.txt"), "b-level is off");
        let list: serde_json::Value =
            serde_json::from_str(&platypus_engine_api::mods::mods_api::list()).unwrap();
        assert_eq!(
            (list[0]["name"].as_str(), list[0]["version"].as_str()),
            (Some("Skins"), Some("2"))
        );
        assert_eq!(list[1]["enabled"], false);
        // Turned on, the later mod wins and adds its file; the choice is saved.
        assert!(platypus_engine_api::mods::mods_api::set_enabled(
            "b-level", true
        ));
        let vfs = mods.update().expect("a new file system");
        assert_eq!(read(&vfs, "assets/hero.txt"), "level");
        assert_eq!(read(&vfs, "assets/new.txt"), "added");
        assert_eq!(
            platypus_engine_api::prefs::json(DISABLED_KEY).as_deref(),
            Some("[]")
        );
        // Both off: the game's own again.
        platypus_engine_api::mods::mods_api::set_enabled("a-skins", false);
        platypus_engine_api::mods::mods_api::set_enabled("b-level", false);
        let vfs = mods.update().unwrap();
        assert_eq!(read(&vfs, "assets/hero.txt"), "game");
        assert!(mods.update().is_none(), "nothing asked");
        let _ = std::fs::remove_dir_all(&root);
        platypus_engine_api::mods::reset();
        platypus_engine_api::prefs::reset();
    }
}
