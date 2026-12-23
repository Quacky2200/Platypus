// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Script mods (`M11-MOD-03..04`): a game whose `project.json` sets `scriptMods` runs the scripts of
//! its enabled mods (`mod.json` `script`: a `.ts` / `.tsx` file or a `.pbundle` in the mod's folder).
//!
//! Each script is its own program, compiled in a sandbox: against the engine's manifests without
//! [`DENIED`] (the editor's project files, Steam, the mod list) and without the web APIs (`fetch`,
//! `WebSocket`: no network), so a call to any of them fails the compile and the mod is left out,
//! its reason in `Mods.list()`'s `scriptStatus`. What a mod can still reach is the game's own world
//! through the engine (objects, components, assets, UI) and the files of the asset file system the
//! mods are mounted in; there is no file or process access in Platypus at all.
//!
//! The programs run after the game's top level, in mount order, each with its own symbol prefix
//! and header range (programs share one heap). Their classes join the game's in one `NativeHost`,
//! so a mod's components live, save and load like the game's. They are compiled once, at start: a
//! hot reload of the game keeps them.

use std::cell::Cell;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use web_ui_ts::jit::{Game, JitOptions, compile_and_load};

/// The namespaces a mod's script may not call.
pub const DENIED: &[&str] = &["Editor", "Steam", "Mods"];

/// Where mods' object headers start (the game's generations are 100 000 apart from 0).
const STRUCT_BASE: u32 = 90_000_000;

thread_local! {
    static ALLOWED: Cell<bool> = const { Cell::new(false) };
}

/// Whether this game takes script mods (`project.json` `scriptMods`); the app says so before it
/// loads the game.
pub fn allow(on: bool) {
    ALLOWED.with(|a| a.set(on));
}

/// A mod's compiled program, kept for as long as the game runs.
pub struct ModProgram {
    pub id: String,
    pub game: Game,
}

fn namespace_of(manifest: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(manifest).ok()?;
    v["namespace"].as_str().map(str::to_owned)
}

/// The game's manifests less what a mod may not call.
pub fn sandbox(all: &[String]) -> Vec<String> {
    let web = platypus_engine_api::web_apis::manifests();
    all.iter()
        .filter(|m| !web.contains(m))
        .filter(|m| namespace_of(m).is_none_or(|n| !DENIED.contains(&n.as_str())))
        .cloned()
        .collect()
}

/// A mod's script source: `script` inside `folder` (a path out of it is refused).
fn source(folder: &Path, script: &str) -> Result<String> {
    let base = folder
        .canonicalize()
        .map_err(|e| anyhow!("its folder: {e}"))?;
    let path = base
        .join(script)
        .canonicalize()
        .map_err(|e| anyhow!("`{script}`: {e}"))?;
    if !path.starts_with(&base) {
        bail!("`{script}` is outside the mod's folder");
    }
    if !super::native::is_native(&path) {
        bail!("`{script}` is not a .ts, .tsx or .pbundle file");
    }
    Ok(super::native::Bundle::read(&path)?.source)
}

/// Compiles one mod's script against `manifests` (the sandbox) as program `index`.
fn compile(index: u32, source: &str, manifests: &[String]) -> Result<Game> {
    let prefix = format!("mod{index}_");
    compile_and_load(
        source,
        &JitOptions {
            prefix: &prefix,
            struct_base: STRUCT_BASE + index * 100_000,
            manifests,
            symbols: web_ui_bridge::symbols(),
            ..Default::default()
        },
    )
    .map_err(|e| anyhow!("{e}"))
}

/// Compiles and starts (runs the top level of) each enabled mod's script, in mount order. A mod
/// that can't be read, doesn't compile in the sandbox or throws is left out and its status says
/// why; without `scriptMods` none run ("not allowed"). Call it with the scene current, after the
/// game's top level.
pub fn load(manifests: &[String]) -> Vec<ModProgram> {
    let scripts = platypus_engine_api::mods::scripts();
    if scripts.is_empty() {
        return Vec::new();
    }
    let status = platypus_engine_api::mods::set_script_status;
    if !ALLOWED.with(Cell::get) {
        for (id, _, _) in &scripts {
            status(id, "not allowed");
            tracing::warn!("mod {id}: has a script, but this game doesn't take script mods");
        }
        return Vec::new();
    }
    let sandbox = sandbox(manifests);
    let mut out = Vec::new();
    for (i, (id, folder, script)) in scripts.into_iter().enumerate() {
        let started = source(Path::new(&folder), &script)
            .and_then(|src| compile(i as u32, &src, &sandbox))
            .and_then(|game| {
                game.init()
                    .map_err(|e| anyhow!("its top level threw: {e}"))?;
                Ok(game)
            });
        match started {
            Ok(game) => {
                status(&id, "running");
                tracing::info!("mod {id}: script {script} running");
                out.push(ModProgram { id, game });
            }
            Err(e) => {
                let why = format!("{e:#}");
                tracing::error!("mod {id}: its script is left out: {why}");
                status(&id, &why);
            }
        }
    }
    out
}

/// The host classes of the mods' programs, after the game's.
pub fn classes(mods: &[ModProgram]) -> Vec<ts_rt::HostClass> {
    mods.iter()
        .filter_map(|m| match m.game.classes() {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::error!("mod {}: its classes: {e}", m.id);
                None
            }
        })
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use platypus_engine_api::mods::{ModInfo, set_list};

    fn info(id: &str, folder: &Path, script: &str) -> ModInfo {
        ModInfo {
            id: id.into(),
            name: id.into(),
            version: String::new(),
            description: String::new(),
            folder: folder.display().to_string(),
            enabled: true,
            script: script.into(),
            script_status: String::new(),
        }
    }

    fn status_of(id: &str) -> String {
        let list: serde_json::Value =
            serde_json::from_str(&platypus_engine_api::mods::mods_api::list()).unwrap();
        list.as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .map(|m| m["scriptStatus"].as_str().unwrap_or("").to_owned())
            .unwrap_or_default()
    }

    // M11-MOD-04
    #[test]
    fn the_sandbox_leaves_out_the_editor_steam_mods_and_the_web() {
        let all = super::super::native::manifests();
        let kept = sandbox(&all);
        let names: Vec<String> = kept.iter().filter_map(|m| namespace_of(m)).collect();
        for denied in DENIED {
            assert!(!names.iter().any(|n| n == denied), "{denied} is left out");
        }
        for web in platypus_engine_api::web_apis::manifests() {
            assert!(!kept.contains(&web), "the web APIs are left out");
        }
        for wanted in ["Scene", "Vector3", "Time", "Physics", "Ui"] {
            assert!(
                names.iter().any(|n| n == wanted),
                "{wanted} stays: {names:?}"
            );
        }
        assert!(kept.len() < all.len());
    }

    // M11-MOD-03
    #[test]
    fn a_mods_script_runs_beside_the_game_and_one_reaching_out_of_the_sandbox_is_left_out() {
        let dir = std::env::temp_dir().join(format!("platypus_mod_scripts_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let make = |id: &str, file: &str, text: &str| {
            let d = dir.join(id);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(file), text).unwrap();
            d
        };
        let spinner = make(
            "spinner",
            "main.ts",
            "class Spinner extends Component {\n\
               onUpdate(dt: number): void {\n\
                 const t = this.gameObject!.transform;\n\
                 const p = t.localPosition;\n\
                 t.localPosition = new Vector3(p.x + dt, p.y, p.z);\n\
               }\n\
             }\n\
             register(Spinner);",
        );
        let thief = make("thief", "main.ts", "Steam.cloudWrite(\"stolen\", \"x\");");
        let outside = make("outside", "mod.json", "{}");
        std::fs::write(dir.join("evil.ts"), "let a = 1;").unwrap();
        set_list(vec![
            info("spinner", &spinner, "main.ts"),
            info("thief", &thief, "main.ts"),
            info("outside", &outside, "../evil.ts"),
        ]);
        allow(true);
        let mut scene = platypus_scene::Scene::new();
        let mut ui = web_ui_dom::UiTree::new(400.0, 300.0);
        let bundle = super::super::native::Bundle {
            source: "class Game extends Component {}\nregister(Game);".into(),
            ..Default::default()
        };
        let mut n = super::super::native::Native::load(bundle, &mut scene, &mut ui)
            .expect("the game compiles");
        assert_eq!(
            n.classes(),
            ["Game", "Spinner"],
            "the mod's class joins the game's"
        );
        assert_eq!(status_of("spinner"), "running");
        let go = scene.find("Spinner").expect("the mod's starting object");
        for i in 0..2 {
            n.frame(&mut scene, &mut ui, 0.5, 16.0 * (i + 1) as f64);
        }
        let x = scene.local(go).unwrap().position.x;
        assert!((x - 1.0).abs() < 1e-5, "the mod's component runs: {x}");
        let thief = status_of("thief");
        assert!(
            thief.contains("Steam"),
            "Steam is out of the sandbox: {thief}"
        );
        assert!(
            status_of("outside").contains("outside the mod's folder"),
            "{}",
            status_of("outside")
        );
        drop(n);
        platypus_engine_api::mods::reset();
        std::fs::remove_dir_all(&dir).ok();
    }

    // M11-MOD-03
    #[test]
    fn a_game_without_script_mods_runs_none() {
        // (A test of its own: two games loaded on one thread would share header numbers.)
        let dir = std::env::temp_dir().join(format!("platypus_mod_off_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("main.ts"),
            "class Spinner extends Component {}\nregister(Spinner);",
        )
        .unwrap();
        set_list(vec![info("spinner", &dir, "main.ts")]);
        allow(false);
        let bundle = super::super::native::Bundle {
            source: "let a = 1;".into(),
            ..Default::default()
        };
        let mut scene = platypus_scene::Scene::new();
        let mut ui = web_ui_dom::UiTree::new(400.0, 300.0);
        let n = super::super::native::Native::load(bundle, &mut scene, &mut ui).unwrap();
        assert!(n.classes().is_empty(), "the mod's class isn't there");
        assert_eq!(status_of("spinner"), "not allowed");
        platypus_engine_api::mods::reset();
        std::fs::remove_dir_all(&dir).ok();
    }
}
