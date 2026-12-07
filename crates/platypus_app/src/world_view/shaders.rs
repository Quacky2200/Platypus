// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Custom surface shaders and their materials on the app's side (`M11-SHD-*`): a material whose
//! `shader` names a WGSL file of the game gets that shader, loaded once per file and checked on
//! the CPU (`platypus_render::world::shader`), and its values packed by the shader's `Properties`.
//! What changed is queued for the renderer ([`ShaderUpload`]); a changed file is loaded again and
//! its materials packed again (its properties may have moved).

use std::collections::HashMap;
use std::path::Path;

use platypus_render::world::shader::{self, ShaderProperty};

/// What the renderer is to take in.
#[derive(Debug)]
pub(crate) enum ShaderUpload {
    Shader {
        id: u32,
        source: String,
        path: String,
    },
    Material {
        id: u32,
        shader: u32,
        values: Vec<u8>,
        /// The shader's own textures by slot (`Material.setTexture`).
        textures: [Option<u32>; 2],
    },
}

/// A shader file: its id, its properties (`None`: it failed to load or compile), and the names
/// it gives its two textures.
struct Loaded {
    id: u32,
    properties: Option<Vec<ShaderProperty>>,
    texture_names: [Option<String>; 2],
}

/// A material sent: its shader, values and their packed bytes, and its textures.
struct Sent {
    path: String,
    values: Vec<(String, [f32; 4])>,
    bytes: Vec<u8>,
    textures: [Option<u32>; 2],
}

#[derive(Default)]
pub(crate) struct Shaders {
    files: HashMap<String, Loaded>,
    materials: HashMap<u32, Sent>,
    pub(crate) uploads: Vec<ShaderUpload>,
}

impl Shaders {
    /// Loads (or loads again) the shader file `path`, keeping its id.
    fn load(&mut self, root: &Path, path: &str) {
        let id = self
            .files
            .get(path)
            .map_or(self.files.len() as u32 + 1, |f| f.id);
        // `builtin:water`: one the engine brings.
        let read = match shader::builtin(path) {
            Some(source) => Ok(source.as_bytes().to_vec()),
            None => platypus_core::read_asset(root, path),
        };
        let mut texture_names = [None, None];
        // A shader graph (`.shadergraph`) is made into the WGSL a game would write.
        let read = read.and_then(|bytes| {
            if !platypus_render::world::shader_graph::is_graph(path) {
                return Ok(bytes);
            }
            let text = String::from_utf8_lossy(&bytes);
            platypus_render::world::shader_graph::compile(&text, path)
                .map(String::into_bytes)
                .map_err(std::io::Error::other)
        });
        let properties = match read {
            Ok(bytes) => {
                let source = String::from_utf8_lossy(&bytes).into_owned();
                texture_names = shader::texture_names(&source);
                match shader::shader_info(&source, path) {
                    Ok(p) => {
                        self.uploads.push(ShaderUpload::Shader {
                            id,
                            source,
                            path: path.to_owned(),
                        });
                        Some(p)
                    }
                    Err(e) => {
                        tracing::warn!("shader `{path}`:\n{e}");
                        None
                    }
                }
            }
            Err(e) => {
                tracing::warn!("shader `{path}`: {e}");
                None
            }
        };
        self.files.insert(
            path.to_owned(),
            Loaded {
                id,
                properties,
                texture_names,
            },
        );
    }

    /// Material `id` drawn with the shader in file `path` with `values`: what the renderer has of
    /// it is brought up to date. Gives the material to draw with (0: the standard shader, when
    /// the file failed).
    pub(crate) fn material(
        &mut self,
        root: &Path,
        id: u32,
        path: &str,
        values: Vec<(String, [f32; 4])>,
        textures: &[(String, u32)],
    ) -> u32 {
        if !self.files.contains_key(path) {
            self.load(root, path);
        }
        let file = &self.files[path];
        let Some(properties) = &file.properties else {
            return 0;
        };
        let bytes = shader::pack(properties, &values);
        // Each texture the material set goes to the slot its shader names it in.
        let slots = file.texture_names.clone().map(|name| {
            let name = name?;
            textures.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
        });
        let fresh = self
            .materials
            .get(&id)
            .is_none_or(|s| s.path != path || s.bytes != bytes || s.textures != slots);
        if fresh {
            self.uploads.push(ShaderUpload::Material {
                id,
                shader: file.id,
                values: bytes.clone(),
                textures: slots,
            });
            self.materials.insert(
                id,
                Sent {
                    path: path.to_owned(),
                    values,
                    bytes,
                    textures: slots,
                },
            );
        }
        id
    }

    /// A file changed on disk: if it is a shader, it loads again and its materials are packed
    /// again. Whether it was one.
    pub(crate) fn reload(&mut self, root: &Path, key: &str) -> bool {
        if !self.files.contains_key(key) {
            return false;
        }
        self.load(root, key);
        let file = &self.files[key];
        if let Some(properties) = &file.properties {
            for (&id, sent) in self.materials.iter_mut().filter(|(_, s)| s.path == key) {
                sent.bytes = shader::pack(properties, &sent.values);
                self.uploads.push(ShaderUpload::Material {
                    id,
                    shader: file.id,
                    values: sent.bytes.clone(),
                    textures: sent.textures,
                });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-SHD-03
    #[test]
    fn materials_load_their_shader_once_and_send_values_only_when_they_change() {
        let dir = std::env::temp_dir().join(format!("platypus-shaders-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("shaders")).unwrap();
        let file = dir.join("shaders/tint.wgsl");
        std::fs::write(
            &file,
            "struct Properties { tint: vec4<f32> };\nfn surface(in: SurfaceIn, s: Surface) -> Surface { var o = s; o.albedo = props.tint.rgb; return o; }\n",
        )
        .unwrap();
        let mut s = Shaders::default();
        let red = vec![("tint".to_owned(), [1.0, 0.0, 0.0, 1.0])];
        assert_eq!(
            s.material(&dir, 5, "shaders/tint.wgsl", red.clone(), &[]),
            5
        );
        assert_eq!(
            s.material(&dir, 6, "shaders/tint.wgsl", red.clone(), &[]),
            6
        );
        let shaders = s
            .uploads
            .iter()
            .filter(|u| matches!(u, ShaderUpload::Shader { .. }))
            .count();
        assert_eq!(shaders, 1, "one load for both materials");
        assert_eq!(s.uploads.len(), 3);
        s.uploads.clear();
        s.material(&dir, 5, "shaders/tint.wgsl", red, &[]);
        assert!(s.uploads.is_empty(), "the same values aren't sent again");
        // The file changes: the shader and both its materials go again, the values moved.
        std::fs::write(
            &file,
            "struct Properties { pad: vec4<f32>, tint: vec4<f32> };\n",
        )
        .unwrap();
        assert!(s.reload(&dir, "shaders/tint.wgsl"));
        assert!(!s.reload(&dir, "textures/a.png"));
        assert_eq!(s.uploads.len(), 3);
        let moved = s.uploads.iter().find_map(|u| match u {
            ShaderUpload::Material { id: 5, values, .. } => Some(values.clone()),
            _ => None,
        });
        let at16 = moved.map(|v| f32::from_le_bytes(v[16..20].try_into().unwrap()));
        assert_eq!(at16, Some(1.0));
        // A broken file: its materials draw with the standard shader.
        std::fs::write(
            dir.join("shaders/bad.wgsl"),
            "fn surface() -> f32 { return 1.0 }",
        )
        .unwrap();
        assert_eq!(s.material(&dir, 7, "shaders/bad.wgsl", Vec::new(), &[]), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
