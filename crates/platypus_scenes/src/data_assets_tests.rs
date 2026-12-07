// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Data assets: loaded once, shared, hidden, kept across scene loads.

use crate::{data_assets, manager};
use platypus_scene::ObjectId;
use std::cell::RefCell;
use std::rc::Rc;
use ts_api::callback::HandleArg;
use ts_api::{Callback, Handle};

const SWORD: &str = r#"{"format":"platypus.prefab","version":1,"name":"Sword","root":
  {"id":1,"name":"Sword","components":[{"id":2,"type":"Weapon","properties":{"damage":12,"name":"Sword"}}]}}"#;

type Got = Rc<RefCell<Vec<Result<ObjectId, String>>>>;

fn callbacks(got: &Got) -> (Callback<(HandleArg<ObjectId>,)>, Callback<(String,)>) {
    let (a, b) = (got.clone(), got.clone());
    (
        Callback::from_fn(move |(o,): (HandleArg<ObjectId>,)| a.borrow_mut().push(Ok(o.0))),
        Callback::from_fn(move |(e,): (String,)| b.borrow_mut().push(Err(e))),
    )
}

// M11-DAT-01
#[test]
fn a_data_asset_is_hidden_switched_off_and_kept_across_scene_loads() {
    manager::reset();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    let sword = data_assets::load_text("data/sword.json", SWORD).unwrap();
    let (name, active, flags, parent) = crate::data::sc(|s| {
        (
            s.name(sword).unwrap_or_default().to_owned(),
            s.active(sword),
            s.hide_flags(sword),
            s.parent(sword),
        )
    })
    .unwrap();
    assert_eq!(name, "Sword");
    assert!(!active, "no update hooks: the holder is switched off");
    assert_eq!(flags, 61, "HideAndDontSave");
    assert!(parent.is_some());
    // A single-mode scene load unloads the scene's objects, not the data.
    manager::load_scene(
        r#"{"format":"platypus.scene","version":1,"name":"Level","objects":[]}"#,
        false,
    )
    .unwrap();
    assert_eq!(data_assets::get("data/sword.json"), Some(sword));
    assert_eq!(data_assets::loaded(), ["data/sword.json"]);
    assert!(data_assets::unload("data/sword.json"));
    assert_eq!(data_assets::get("data/sword.json"), None);
    assert!(!data_assets::unload("data/sword.json"));
    assert!(data_assets::load_text("data/bad.json", "{").is_err());
}

// M11-ASY-09
#[test]
fn file_requests_count_as_pending_until_the_host_answers() {
    use platypus_engine_api::loading;
    manager::reset();
    loading::reset();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    let got: Got = Rc::default();
    let (ok, err) = callbacks(&got);
    data_assets::load("data/sword.json", ok.clone(), err.clone());
    data_assets::load("data/none.json", ok, err);
    let scene_request = manager::request_load("levels/one.scene", true);
    assert_eq!(loading::pending(), 3);
    let all = Rc::new(RefCell::new(0));
    let heard = all.clone();
    loading::when_all_loaded(Callback::from_fn(move |()| *heard.borrow_mut() += 1));
    let prefabs = manager::take_prefab_requests();
    manager::finish_prefab(prefabs[0].0, Ok(SWORD)).unwrap();
    let _ = manager::finish_prefab(prefabs[1].0, Err("not found"));
    assert_eq!(loading::pending(), 1);
    assert!((loading::progress() - 2.0 / 3.0).abs() < 1e-9);
    assert_eq!(*all.borrow(), 0);
    manager::fail_load(scene_request, "missing");
    assert_eq!((loading::pending(), *all.borrow()), (0, 1));
    assert_eq!(loading::failed(), 2, "the missing prefab and scene");
}

// M11-DAT-03
#[test]
fn a_data_asset_referring_to_another_loads_it_first_and_saves_the_reference_by_path() {
    manager::reset();
    crate::ensure_kinds();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    // The referenced data is a real kind's component (an unknown class would be opaque).
    let lens = r#"{"format":"platypus.prefab","version":1,"name":"Lens","root":
      {"id":1,"name":"Lens","components":[{"id":2,"type":"Camera","properties":{"fieldOfView":12}}]}}"#;
    let goblin = r#"{"format":"platypus.prefab","version":1,"name":"Goblin","root":
      {"id":1,"name":"Goblin","components":[{"id":2,"type":"EnemyKind","properties":{"eye":{"$data":"data/lens.json"}}}]}}"#;
    let got: Got = Rc::default();
    let (ok, err) = callbacks(&got);
    data_assets::load("data/goblin.json", ok, err);
    let first = manager::take_prefab_requests();
    manager::finish_prefab(first[0].0, Ok(goblin)).unwrap();
    // The goblin waits for the lens its file refers to.
    assert!(got.borrow().is_empty());
    let lens_request = manager::take_prefab_requests();
    assert_eq!(lens_request.len(), 1);
    assert_eq!(lens_request[0].1, "data/lens.json");
    manager::finish_prefab(lens_request[0].0, Ok(lens)).unwrap();
    let goblin_object = got.borrow()[0].clone().unwrap();
    let lens_object = data_assets::get("data/lens.json").unwrap();
    let camera = crate::data::components_of(lens_object.to_raw())[0].1;
    let eye = crate::data::opaque_components(goblin_object)[0].data["properties"]["eye"].clone();
    assert_eq!(
        eye,
        platypus_kinds::component_ref("Camera", camera),
        "the lens's component"
    );
    // A scene file refers to it the same way; saved, the reference is the lens's file again.
    manager::load_scene(
        r#"{"format":"platypus.scene","version":1,"name":"Level","objects":[{"id":1,"name":"Spy",
          "components":[{"id":2,"type":"Watcher","properties":{"eye":{"$data":"data/lens.json"}}}]}]}"#,
        false,
    )
    .unwrap();
    let spy = crate::data::sc(|s| s.find("Spy")).flatten().unwrap();
    let eye = crate::data::opaque_components(spy)[0].data["properties"]["eye"].clone();
    assert_eq!(eye, platypus_kinds::component_ref("Camera", camera));
    let saved = manager::serialize(manager::active()).unwrap();
    assert!(
        saved.contains(r#""eye":{"$data":"data/lens.json"}"#),
        "{saved}"
    );
}

const LENS: &str = r#"{"format":"platypus.prefab","version":1,"name":"Lens","root":
  {"id":1,"name":"Lens","components":[{"id":2,"type":"Camera","properties":{"fieldOfView":12}}]}}"#;

// M11-DAT-04
#[test]
fn a_data_asset_by_guid_reloads_in_place_and_survives_a_save_and_restore() {
    use platypus_engine_api::assets::{AssetEntry, set_assets};
    manager::reset();
    crate::ensure_kinds();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    set_assets(vec![AssetEntry {
        path: "data/lens.json".into(),
        guid: "0123abcd".into(),
        importer_json: "{}".into(),
    }]);
    // By GUID or by path: one data asset.
    let lens = data_assets::load_text("guid:0123abcd", LENS).unwrap();
    assert_eq!(data_assets::get("data/lens.json"), Some(lens));
    assert_eq!(data_assets::get("guid:0123abcd"), Some(lens));
    assert_eq!(data_assets::loaded(), ["data/lens.json"]);
    let camera = crate::data::components_of(lens.to_raw())[0].1;
    // Its file can be written although the object is flagged don't-save.
    let text = data_assets::file_json(lens).unwrap().to_string();
    assert!(text.contains(r#""fieldOfView":12"#), "{text}");
    // A changed file: the same object and component take the new values.
    let changed = LENS.replace("12", "30");
    assert_eq!(
        data_assets::reload_text("data/lens.json", &changed),
        Ok(true)
    );
    assert_eq!(data_assets::get("data/lens.json"), Some(lens));
    assert_eq!(crate::data::components_of(lens.to_raw())[0].1, camera);
    let text = data_assets::file_json(lens).unwrap().to_string();
    assert!(text.contains(r#""fieldOfView":30"#), "{text}");
    assert_eq!(data_assets::reload_text("data/none.json", LENS), Ok(false));
    // A script hot reload: saved, forgotten, brought back with the new values.
    let saved = data_assets::save_all();
    manager::reset();
    assert_eq!(data_assets::get("data/lens.json"), None);
    assert!(data_assets::restore_all(&saved).is_empty());
    let back = data_assets::get("data/lens.json").unwrap();
    let text = data_assets::file_json(back).unwrap().to_string();
    assert!(text.contains(r#""fieldOfView":30"#), "{text}");
}

// M11-DAT-05
#[test]
fn a_scene_file_waits_for_the_data_assets_it_names() {
    manager::reset();
    crate::ensure_kinds();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    let id = manager::request_load("levels/spy.scene", false);
    let level: serde_json::Value = serde_json::from_str(
        r#"{"format":"platypus.scene","version":1,"name":"Level","objects":[{"id":1,"name":"Spy",
          "components":[{"id":2,"type":"Watcher","properties":{"eye":{"$data":"data/lens.json"}}}]}]}"#,
    )
    .unwrap();
    assert_eq!(manager::finish_load_data(id, level), Ok(0), "waiting");
    assert!(crate::data::sc(|s| s.find("Spy")).flatten().is_none());
    let lens_request = manager::take_prefab_requests();
    assert_eq!(lens_request[0].1, "data/lens.json");
    manager::finish_prefab(lens_request[0].0, Ok(LENS)).unwrap();
    // Built once the lens is in: its reference resolved, no warning.
    let spy = crate::data::sc(|s| s.find("Spy")).flatten().unwrap();
    let camera =
        crate::data::components_of(data_assets::get("data/lens.json").unwrap().to_raw())[0].1;
    let eye = crate::data::opaque_components(spy)[0].data["properties"]["eye"].clone();
    assert_eq!(eye, platypus_kinds::component_ref("Camera", camera));
    assert!(
        !crate::data::take_warnings()
            .iter()
            .any(|w| w.contains("not loaded"))
    );
}

// M11-DAT-02
#[test]
fn loads_read_the_file_once_and_share_the_object() {
    manager::reset();
    let mut scene = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    let got: Got = Rc::default();
    let (ok, err) = callbacks(&got);
    data_assets::load("data/sword.json", ok.clone(), err.clone());
    // A second load while the first waits joins it: one file request.
    data_assets::load("data/sword.json", ok.clone(), err.clone());
    let requests = manager::take_prefab_requests();
    assert_eq!(requests.len(), 1);
    assert!(
        got.borrow().is_empty(),
        "nothing until the host reads the file"
    );
    manager::finish_prefab(requests[0].0, Ok(SWORD)).unwrap();
    let first = got.borrow()[0].clone().unwrap();
    assert_eq!(got.borrow()[1], Ok(first));
    // Loaded: the next load answers at once, with the same object.
    data_assets::load("data/sword.json", ok.clone(), err.clone());
    assert!(manager::take_prefab_requests().is_empty());
    assert_eq!(got.borrow()[2], Ok(first));
    // A missing file rejects everyone waiting for it.
    data_assets::load("data/none.json", ok, err);
    let id = manager::take_prefab_requests()[0].0;
    let _ = manager::finish_prefab(id, Err("not found"));
    assert!(
        got.borrow()[3]
            .as_ref()
            .is_err_and(|e| e.contains("not found"))
    );
}
