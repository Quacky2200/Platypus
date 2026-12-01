// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Material assets (`M11-MAT-*`): `.mat` files of the game holding a material as JSON, in the form
//! a scene saves one (its fields, `shader` and `properties`), with textures named by path
//! (`"mainTexture": "assets/rock.png"`) or by a texture definition (`{ "src": .., "linear": true }`).
//!
//! `Material.load(path)` reads a file once and gives every load of it the same material, as a
//! Unity material asset: changing it changes everything that uses it, and when the file changes
//! on disk the material takes its new values ([`reload`]). A scene saves such a material as its
//! file (`{"src": path}`), not its values. `Material.toJSON(material)` writes the form a file
//! holds; the editor's material inspector will edit these files.

use crate::{
    MaterialData, MaterialRef, create_material, load_material, read_material, remove_material,
    save_material, with_material,
};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;

/// Texture fields, and whether their texture holds data (read linearly) rather than colours.
const TEXTURES: &[(&str, bool)] = &[
    ("mainTexture", false),
    ("normalMap", true),
    ("metallicGlossMap", true),
    ("occlusionMap", true),
    ("emissionMap", false),
    ("detailAlbedoMap", false),
];

thread_local! {
    /// Loaded files by path.
    static FILES: RefCell<HashMap<String, MaterialRef>> = RefCell::new(HashMap::new());
}

/// Forgets which files were loaded (a new game, or a test).
pub fn reset() {
    FILES.with(|f| f.borrow_mut().clear());
}

/// The material of the file `path`, read the first time.
pub fn load(path: &str) -> Result<MaterialRef, String> {
    let path = path.trim().trim_start_matches("./");
    if let Some(m) = FILES.with(|f| f.borrow().get(path).copied())
        && read_material(m, |_| ()).is_some()
    {
        return Ok(m);
    }
    let text = read(path)?;
    let m = create_material();
    fill(m, &text).map_err(|e| format!("{path}: {e}"))?;
    FILES.with(|f| f.borrow_mut().insert(path.to_owned(), m));
    Ok(m)
}

/// A changed file on disk: a material loaded from it takes its new values. Whether it was one.
pub fn reload(path: &str) -> bool {
    let Some(m) = FILES.with(|f| f.borrow().get(path).copied()) else {
        return false;
    };
    match read(path).and_then(|text| fill(m, &text)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("material {path}: {e}");
            true
        }
    }
}

/// The file a material was loaded from.
pub fn path_of(m: MaterialRef) -> Option<String> {
    FILES.with(|f| {
        f.borrow()
            .iter()
            .find(|(_, x)| **x == m)
            .map(|(p, _)| p.clone())
    })
}

/// A new material from the JSON of a `.mat` file.
pub fn from_json(text: &str) -> Result<MaterialRef, String> {
    let m = create_material();
    fill(m, text)?;
    Ok(m)
}

/// A material as a `.mat` file holds it: its values, textures as their definitions (by path).
/// Textures made from pixels can't be named and are left out.
pub fn to_json(m: MaterialRef) -> String {
    let mut saved = save_material(m);
    for (field, _) in TEXTURES {
        if let Some(v) = saved.get_mut(*field) {
            *v = texture_definition(v);
        }
    }
    serde_json::to_string_pretty(&Value::Object(saved)).unwrap_or_default()
}

fn read(path: &str) -> Result<String, String> {
    let bytes = platypus_core::read_asset(std::path::Path::new(""), path)
        .map_err(|e| format!("{path}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8 text"))
}

/// Sets every value of `m` from a file's JSON (what it leaves out goes back to the default).
fn fill(m: MaterialRef, text: &str) -> Result<(), String> {
    let Value::Object(mut props) =
        serde_json::from_str::<Value>(text).map_err(|e| format!("not JSON: {e}"))?
    else {
        return Err("not a JSON object".into());
    };
    props.remove("$type");
    for (field, linear) in TEXTURES {
        if let Some(v) = props.get_mut(*field) {
            *v = texture_handle(v, *linear)?;
        }
    }
    // The defaults, from a material made and freed again.
    let fresh = create_material();
    let defaults = read_material(fresh, MaterialData::clone);
    remove_material(fresh);
    if let Some(defaults) = defaults {
        with_material(m, |d| *d = defaults);
    }
    for warning in load_material(m, &props) {
        eprintln!("material: {warning}");
    }
    Ok(())
}

/// A texture field's value as the material loader takes it: a placeholder of a texture made from
/// a path or a definition (a placeholder or null as they are).
fn texture_handle(v: &Value, linear: bool) -> Result<Value, String> {
    let def = match v {
        Value::String(src) => {
            let mut def = Map::new();
            def.insert("src".into(), Value::String(src.clone()));
            def.insert("linear".into(), Value::Bool(linear));
            def
        }
        Value::Object(o) if o.contains_key("src") => o.clone(),
        other => return Ok(other.clone()),
    };
    let kind = platypus_kinds::get_asset("Texture").ok_or("no Texture kind")?;
    let handle = (kind.create)(&Value::Object(def))?;
    Ok(platypus_kinds::asset_ref("Texture", handle))
}

/// A texture placeholder as a file names it: its definition (null for one made from pixels).
fn texture_definition(v: &Value) -> Value {
    let Some(handle) = platypus_kinds::asset_handle(v, "Texture").filter(|h| *h != 0) else {
        return Value::Null;
    };
    platypus_kinds::get_asset("Texture")
        .and_then(|k| (k.describe)(handle))
        .map(|mut def| {
            if let Some(o) = def.as_object_mut() {
                o.remove("type");
            }
            def
        })
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextureRef, texture_info};
    use std::sync::{Arc, RwLock};

    /// Files in memory, changeable while in use.
    #[derive(Default)]
    struct Files(RwLock<HashMap<String, Vec<u8>>>);

    impl platypus_core::AssetFs for Files {
        fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
            self.0
                .read()
                .unwrap()
                .get(path)
                .cloned()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, path.to_owned()))
        }
        fn open_range(&self, path: &str) -> std::io::Result<Arc<dyn platypus_core::RangeRead>> {
            Err(std::io::Error::other(format!("{path}: no ranges here")))
        }
        fn exists(&self, path: &str) -> bool {
            self.0.read().unwrap().contains_key(path)
        }
        fn list(&self) -> Vec<String> {
            self.0.read().unwrap().keys().cloned().collect()
        }
        fn pack_of(&self, _: &str) -> String {
            String::new()
        }
    }

    const ROCK: &str = r#"{
        "color": [0.5, 0.4, 0.3, 1],
        "smoothness": 0.2,
        "mainTexture": "assets/rock.png",
        "normalMap": "assets/rock_n.png",
        "shader": "assets/shaders/toon.wgsl",
        "properties": { "bands": [3] }
    }"#;

    // M11-MAT-01
    #[test]
    fn a_material_file_loads_once_with_its_textures_and_takes_changes() {
        crate::reset();
        crate::register_kinds();
        let files = Arc::new(Files::default());
        files
            .0
            .write()
            .unwrap()
            .insert("materials/rock.mat".into(), ROCK.into());
        platypus_core::with_asset_fs(files.clone(), || {
            let m = load("materials/rock.mat").expect("loads");
            assert_eq!(load("./materials/rock.mat"), Ok(m), "one material per file");
            assert_eq!(m.smoothness(), 0.2);
            assert_eq!(m.shader(), "assets/shaders/toon.wgsl");
            assert_eq!(m.get_float("bands"), 3.0);
            let main = texture_info(m.main_texture()).unwrap();
            assert_eq!(main.src.as_deref(), Some("assets/rock.png"));
            assert!(!main.linear, "colours");
            assert!(
                texture_info(m.normal_map()).unwrap().linear,
                "a normal map is data"
            );
            // Written out and read back: the same values, textures by path.
            let json = to_json(m);
            assert!(json.contains("\"src\": \"assets/rock.png\""), "{json}");
            let copy = from_json(&json).unwrap();
            assert_ne!(copy, m);
            assert_eq!(to_json(copy), json);
            // The file changes: the same material takes the new values, the rest back to defaults.
            files.0.write().unwrap().insert(
                "materials/rock.mat".into(),
                br#"{ "smoothness": 0.9 }"#.to_vec(),
            );
            assert!(reload("materials/rock.mat"));
            assert!(!reload("materials/other.mat"));
            assert_eq!(m.smoothness(), 0.9);
            assert_eq!(m.main_texture(), TextureRef(0));
            assert_eq!(m.shader(), "");
            // Scenes save it as its file and load the same material from it.
            let kind = platypus_kinds::get_asset("Material").unwrap();
            let def = (kind.describe)(u64::from(m.0)).unwrap();
            assert_eq!(def, serde_json::json!({ "src": "materials/rock.mat" }));
            assert_eq!((kind.create)(&def), Ok(u64::from(m.0)));
            // A script's material saves as its values.
            let own = MaterialRef::create();
            let def = (kind.describe)(u64::from(own.0)).unwrap();
            assert!(def.get("smoothness").is_some());
            assert!(load("materials/missing.mat").is_err());
        });
    }
}
