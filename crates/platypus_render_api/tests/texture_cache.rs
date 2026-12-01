// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Texture.load` shares textures (RDY-TEX-02).
use platypus_render_api::{TextureRef, load_texture};

fn load(src: &str, filter: &str) -> TextureRef {
    load_texture(src, filter, "", true, f64::NAN, false)
}

// RDY-TEX-02
#[test]
fn the_same_file_with_the_same_settings_is_one_texture() {
    platypus_render_api::reset();
    let a = load("art/a.png", "");
    assert_eq!(load("art/a.png", ""), a, "a scene loaded again shares it");
    assert_ne!(load("art/b.png", ""), a, "another file");
    assert_ne!(load("art/a.png", "point"), a, "other settings");
    // One load command per texture, not per call.
    let made = platypus_render_api::take_commands().len();
    assert_eq!(made, 3);
}

// M11-ASY-08
#[test]
fn texture_files_are_pending_until_loaded_or_freed() {
    use platypus_engine_api::loading;
    platypus_render_api::reset();
    loading::reset();
    let a = load("art/a.png", "");
    let b = load("art/b.png", "");
    assert_eq!(load("art/a.png", ""), a);
    assert_eq!(loading::pending(), 2, "a shared texture counts once");
    platypus_render_api::texture_loaded(a, 4, 4);
    assert_eq!(loading::pending(), 1);
    b.destroy();
    assert_eq!(
        loading::pending(),
        0,
        "a texture freed while loading no longer holds it up"
    );
    assert_eq!(load("art/a.png", ""), a);
    assert_eq!(loading::pending(), 0, "already loaded");
}
