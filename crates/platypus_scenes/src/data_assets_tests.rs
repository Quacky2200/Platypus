// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Data assets: loaded once, shared, hidden, kept across scene loads.

use crate::{data_assets, manager};
use platypus_scene::ObjectId;
use std::cell::RefCell;
use std::rc::Rc;
use ts_api::Callback;
use ts_api::callback::HandleArg;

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
