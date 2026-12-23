// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Mods` (`M11-MOD-*`): content mods. A mod is a folder of assets laid over the game's own: a
//! path the mod has is read from the mod (a new skin, a level, a translation, a sound), the rest
//! from the game. The host finds the folders in the game's `mods/` folder at start (and any a
//! script adds, such as Steam Workshop items' folders), mounts the enabled ones over the game's
//! assets in order (a later one wins), and remembers which the player turned off. Scripts list
//! them and turn them on and off here; a change takes effect for assets loaded after it.
//!
//! A game whose `project.json` sets `scriptMods` also runs mods' scripts (`mod.json` `script`: a
//! `.ts` / `.tsx` file or a `.pbundle`), at start: each is compiled in a sandbox, against the
//! engine without `Editor`, `Steam`, `Mods` and the web's networking (no files beyond its assets,
//! no network), and its components join the game's. A mod that doesn't compile there is left out
//! (`scriptStatus` says why); a change to the set takes effect at the next start.

use serde_json::json;
use std::cell::RefCell;
use ts_api::ts_api;

/// The `PlayerPrefs` key holding the ids of the mods the player turned off (a JSON list).
pub const DISABLED_KEY: &str = "platypus.mods.disabled";

/// A mod as scripts see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModInfo {
    /// Its folder's name (in `mods/`), or `workshop:<item id>` for a Workshop item.
    pub id: String,
    /// From its `mod.json` (`name`, `version`, `description`), else its folder's name.
    pub name: String,
    pub version: String,
    pub description: String,
    /// Where its files are.
    pub folder: String,
    pub enabled: bool,
    /// Its `mod.json`'s `script` (relative to its folder; "" for a data mod).
    pub script: String,
    /// How its script fared: "" (none, or not run), `running`, `not allowed` (the game doesn't
    /// take script mods), or the reason it was left out.
    pub script_status: String,
}

/// What a script asked of the mods, for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModRequest {
    SetEnabled(String, bool),
    /// A folder of assets to add as a mod (a Workshop item's), with its id.
    AddFolder {
        id: String,
        folder: String,
    },
}

#[derive(Default)]
struct State {
    mods: Vec<ModInfo>,
    requests: Vec<ModRequest>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The host's list of mods, in mount order (after a scan or a change).
pub fn set_list(mods: Vec<ModInfo>) {
    STATE.with(|s| s.borrow_mut().mods = mods);
}

/// Records how mod `id`'s script fared (`ModInfo::script_status`).
pub fn set_script_status(id: &str, status: &str) {
    STATE.with(|s| {
        if let Some(m) = s.borrow_mut().mods.iter_mut().find(|m| m.id == id) {
            m.script_status = status.to_owned();
        }
    });
}

/// The enabled mods with scripts, in mount order: (id, folder, script).
pub fn scripts() -> Vec<(String, String, String)> {
    STATE.with(|s| {
        s.borrow()
            .mods
            .iter()
            .filter(|m| m.enabled && !m.script.is_empty())
            .map(|m| (m.id.clone(), m.folder.clone(), m.script.clone()))
            .collect()
    })
}

/// What scripts asked since the last call, oldest first.
pub fn take_requests() -> Vec<ModRequest> {
    STATE.with(|s| std::mem::take(&mut s.borrow_mut().requests))
}

/// Forgets the list and the requests (a test, or a reload).
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// The game's content mods: `Mods.list()`, `Mods.setEnabled(id, false)`. See
/// docs/platypus-api.md, "Mods".
#[ts_api(namespace = "Mods")]
pub mod mods_api {
    use super::*;

    /// The mods, in the order they are laid over the game (a later one wins), as JSON:
    /// `[{ "id", "name", "version", "description", "folder", "enabled", "script",
    /// "scriptStatus" }]`.
    pub fn list() -> String {
        STATE.with(|s| {
            json!(
                s.borrow()
                    .mods
                    .iter()
                    .map(|m| json!({
                        "id": m.id,
                        "name": m.name,
                        "version": m.version,
                        "description": m.description,
                        "folder": m.folder,
                        "enabled": m.enabled,
                        "script": m.script,
                        "scriptStatus": m.script_status,
                    }))
                    .collect::<Vec<_>>()
            )
            .to_string()
        })
    }

    /// How many mods are on.
    #[property]
    pub fn enabled_count() -> f64 {
        STATE.with(|s| s.borrow().mods.iter().filter(|m| m.enabled).count() as f64)
    }

    /// Turns a mod on or off (remembered for the next start); assets loaded after it come from
    /// the new set. False for an id that isn't a mod.
    pub fn set_enabled(id: &str, on: bool) -> bool {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let Some(m) = s.mods.iter_mut().find(|m| m.id == id) else {
                return false;
            };
            m.enabled = on;
            s.requests.push(ModRequest::SetEnabled(id.to_owned(), on));
            true
        })
    }

    /// Adds a folder of assets as a mod, after the others (a Steam Workshop item's `folder`,
    /// with `workshop:<id>` as its id). It is on unless the player turned it off before.
    pub fn add_folder(id: &str, folder: &str) {
        STATE.with(|s| {
            s.borrow_mut().requests.push(ModRequest::AddFolder {
                id: id.to_owned(),
                folder: folder.to_owned(),
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    // M11-MOD-01
    #[test]
    fn scripts_see_the_mods_and_their_asks_reach_the_host() {
        reset();
        set_list(vec![ModInfo {
            id: "hd-textures".into(),
            name: "HD textures".into(),
            version: "1.2".into(),
            description: String::new(),
            folder: "mods/hd-textures".into(),
            enabled: true,
            script: String::new(),
            script_status: String::new(),
        }]);
        let list: Value = serde_json::from_str(&mods_api::list()).unwrap();
        assert_eq!(list[0]["name"], "HD textures");
        assert_eq!(mods_api::enabled_count(), 1.0);
        assert!(mods_api::set_enabled("hd-textures", false));
        assert!(!mods_api::set_enabled("nothing", false));
        assert_eq!(mods_api::enabled_count(), 0.0, "seen at once");
        mods_api::add_folder("workshop:42", "C:/Steam/workshop/42");
        assert_eq!(
            take_requests(),
            [
                ModRequest::SetEnabled("hd-textures".into(), false),
                ModRequest::AddFolder {
                    id: "workshop:42".into(),
                    folder: "C:/Steam/workshop/42".into()
                }
            ]
        );
        assert!(take_requests().is_empty());
        reset();
    }
}
