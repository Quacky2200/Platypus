// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Asset loads off the game thread (`M11-ASY-*`): a texture's file is read, decoded, bled and
//! given its mip chain on the worker pool, and a model is read and built there, while frames go
//! on. The game thread takes what finished each frame, up to [`UPLOAD_BUDGET`] bytes of
//! textures, and only copies them up; scripts hear `isLoaded` / `whenLoaded` then, as before.
//!
//! Screenshot, bench and headless runs load in turn ([`set_blocking`]): a run must give the same
//! picture every time, whatever the disk and the pool were doing.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use platypus_jobs::Background;
use platypus_render::{CookedTexture, TextureData, TextureFilter, TextureWrap};

use crate::models::{EngineIds, Model};

static BLOCKING: AtomicBool = AtomicBool::new(false);

/// Loads in turn on the game thread (screenshot, bench and headless runs) instead of in the
/// background.
pub fn set_blocking(on: bool) {
    BLOCKING.store(on, Ordering::Relaxed);
}

pub fn blocking() -> bool {
    BLOCKING.load(Ordering::Relaxed)
}

/// Bytes of finished textures taken in one frame; the rest wait for the next (one big texture
/// always goes, however big). Copying is cheap next to decoding, but a level's worth of 4K
/// textures in one frame would still be a hitch.
pub const UPLOAD_BUDGET: usize = 64 << 20;

/// How a texture file is read: the op's settings.
#[derive(Clone, Debug)]
pub struct TextureRequest {
    pub src: String,
    pub filter: TextureFilter,
    pub wrap: TextureWrap,
    pub mipmaps: bool,
    pub anisotropy: u16,
    pub srgb: bool,
}

impl TextureRequest {
    /// Reads and decodes the file (or `data:` URL) to RGBA8, transparent pixels bled.
    pub fn decode(&self, root: &Path) -> Result<TextureData, String> {
        let src = &self.src;
        let bytes = if src.trim_start().starts_with("data:") {
            platypus_core::decode_data_url(src).ok_or("bad data URL")?
        } else {
            platypus_core::read_asset(root, src).map_err(|e| e.to_string())?
        };
        let mut image = image::load_from_memory(&bytes)
            .map_err(|e| format!("`{src}`: {e}"))?
            .to_rgba8();
        let (w, h) = image.dimensions();
        // Colour for transparent pixels, so filtering doesn't leave a pale halo.
        platypus_core::bleed_transparent(&mut image, w as usize, h as usize, 8);
        Ok(TextureData {
            width: w,
            height: h,
            rgba: image.into_raw(),
            filter: self.filter,
            wrap: self.wrap,
            mipmaps: self.mipmaps,
            anisotropy: self.anisotropy,
            srgb: self.srgb,
        })
    }

    /// A cooked copy when there's a fresh one, else the file decoded with its mip chain made:
    /// ready to upload as it is.
    pub fn load(&self, root: &Path) -> Result<CookedTexture, String> {
        match self.cooked(root) {
            Some(cooked) => Ok(cooked),
            None => Ok(CookedTexture::from_data(&self.decode(root)?)),
        }
    }

    /// The cooked copy (`platypus-app --cook`) when there's a fresh one made the same way, with
    /// the script's sampling settings.
    pub fn cooked(&self, root: &Path) -> Option<CookedTexture> {
        if self.src.trim_start().starts_with("data:") {
            return None;
        }
        let mut cooked = crate::cook::cooked_texture(root, &self.src, self.srgb, self.mipmaps)?;
        cooked.filter = self.filter;
        cooked.wrap = self.wrap;
        cooked.anisotropy = self.anisotropy;
        Some(cooked)
    }

    /// What draws while the file loads: one flat texel, mid grey for colours and a flat
    /// normal for data, so a material doesn't flash the missing-texture checker.
    pub fn placeholder(&self) -> TextureData {
        let rgba = if self.srgb {
            vec![128, 128, 128, 255]
        } else {
            vec![128, 128, 255, 255]
        };
        TextureData {
            width: 1,
            height: 1,
            rgba,
            filter: self.filter,
            wrap: self.wrap,
            mipmaps: false,
            anisotropy: 1,
            srgb: self.srgb,
        }
    }
}

/// A file texture as texture streaming's source (`M11-TEX-04..05`): made again from its file,
/// and read a level at a time from its cooked copy when it has a fresh one.
pub struct FileTexture {
    root: PathBuf,
    request: TextureRequest,
    /// The fresh cooked file, found when the source is made (levels are read from it).
    cooked: Option<PathBuf>,
}

impl FileTexture {
    pub fn new(root: &Path, request: TextureRequest) -> Self {
        let cooked = (!request.src.trim_start().starts_with("data:"))
            .then(|| {
                crate::cook::cooked_texture_file(root, &request.src, request.srgb, request.mipmaps)
            })
            .flatten();
        Self {
            root: root.to_path_buf(),
            request,
            cooked,
        }
    }
}

impl platypus_render::TextureSource for FileTexture {
    fn load(&self) -> Option<CookedTexture> {
        self.request.load(&self.root).ok()
    }

    fn level(&self, level: u32) -> Option<Vec<u8>> {
        crate::cook::cooked_texture_level(self.cooked.as_deref()?, level)
    }

    fn reads_levels(&self) -> bool {
        self.cooked.is_some()
    }
}

/// What a background load is of: textures and models have ids of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Of {
    Texture(u32),
    Model(u32),
}

/// A load that came back.
pub enum Done {
    Texture(u32, Result<CookedTexture, String>),
    /// A model by its script id: the path, then the model and the engine ids it took.
    Model(u32, String, Result<(Model, Vec<u32>), String>),
}

impl Done {
    fn of(&self) -> Of {
        match self {
            Self::Texture(id, _) => Of::Texture(*id),
            Self::Model(id, ..) => Of::Model(*id),
        }
    }

    /// The bytes it puts on the GPU.
    fn bytes(&self) -> usize {
        match self {
            Self::Texture(_, Ok(t)) => t.byte_size(),
            Self::Model(_, _, Ok((m, _))) => {
                m.cooked_textures.iter().map(|(_, t)| t.byte_size()).sum()
            }
            _ => 0,
        }
    }
}

/// Loads under way, and finished ones waiting for the upload budget.
#[derive(Default)]
pub struct Loads {
    tasks: Background<(u64, Done)>,
    /// The latest request per texture or model: an older one's result is dropped (the id was
    /// removed, given pixels, or asked for again since).
    latest: HashMap<Of, u64>,
    serial: u64,
    ready: VecDeque<Done>,
}

impl Loads {
    fn begin(&mut self, of: Of) -> u64 {
        self.serial += 1;
        self.latest.insert(of, self.serial);
        self.serial
    }

    /// Forgets any load of texture `id` under way (it was removed or given pixels).
    pub fn cancel_texture(&mut self, id: u32) {
        self.latest.remove(&Of::Texture(id));
    }

    /// Loads texture `id` in the background.
    pub fn texture(&mut self, id: u32, root: PathBuf, request: TextureRequest) {
        let serial = self.begin(Of::Texture(id));
        self.tasks
            .spawn(move || (serial, Done::Texture(id, request.load(&root))));
    }

    /// Loads model `id` (`src`) in the background, its engine ids counted on from `ids`.
    pub fn model(&mut self, id: u32, root: PathBuf, src: String, ids: &EngineIds) {
        let serial = self.begin(Of::Model(id));
        let mut ids = ids.fork();
        self.tasks.spawn(move || {
            let model = crate::cook::cooked_model(&root, &src, &mut ids)
                .map_or_else(|| crate::models::load(&root, &src, &mut ids), Ok)
                .map(|mut m| {
                    // Mips made here, not in the frame that uploads them.
                    let made = m
                        .textures
                        .drain(..)
                        .map(|(t, data)| (t, CookedTexture::from_data(&data)));
                    m.cooked_textures.extend(made);
                    (m, ids.take_recorded())
                });
            (serial, Done::Model(id, src, model))
        });
    }

    /// Loads under way or waiting to be taken.
    pub fn pending(&self) -> usize {
        self.tasks.pending() + self.ready.len()
    }

    /// The loads to apply this frame: those that finished, oldest first, up to the upload
    /// budget (all of them in a blocking run, which waits for every load).
    pub fn take(&mut self) -> Vec<Done> {
        let finished = if blocking() {
            self.tasks.wait_all()
        } else {
            self.tasks.take_finished()
        };
        for (_, result) in finished {
            match result {
                Ok((serial, done)) if self.latest.get(&done.of()) == Some(&serial) => {
                    self.latest.remove(&done.of());
                    self.ready.push_back(done);
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(target: "assets", "a load failed: {e}"),
            }
        }
        let budget = if blocking() {
            usize::MAX
        } else {
            UPLOAD_BUDGET
        };
        let mut out = Vec::new();
        let mut spent = 0usize;
        while let Some(next) = self.ready.front() {
            let bytes = next.bytes();
            if !out.is_empty() && spent + bytes > budget {
                break;
            }
            spent += bytes;
            out.extend(self.ready.pop_front());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platypus_render::TexelFormat;

    fn request(src: &str) -> TextureRequest {
        TextureRequest {
            src: src.into(),
            filter: TextureFilter::default(),
            wrap: TextureWrap::default(),
            mipmaps: true,
            anisotropy: 1,
            srgb: true,
        }
    }

    /// A folder holding `t.png`, a 4 x 2 picture, and `bad.png`, which is not one.
    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("platypus-loads-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut img = image::RgbaImage::new(4, 2);
        for (i, p) in img.pixels_mut().enumerate() {
            *p = image::Rgba([i as u8 * 30, 200, 10, 255]);
        }
        img.save(dir.join("t.png")).unwrap();
        std::fs::write(dir.join("bad.png"), b"not a png").unwrap();
        dir
    }

    fn wait(loads: &mut Loads) -> Vec<Done> {
        let mut out = Vec::new();
        while loads.pending() > 0 {
            out.extend(loads.take());
            std::thread::yield_now();
        }
        out
    }

    // M11-ASY-03: a texture loads in the background with the mip chain set_texture would make.
    #[test]
    fn a_background_texture_comes_back_with_its_mips_made() {
        let dir = folder("mips");
        let req = request("t.png");
        let mut loads = Loads::default();
        loads.texture(7, dir.clone(), req.clone());
        let done = wait(&mut loads);
        let [Done::Texture(7, Ok(t))] = done.as_slice() else {
            panic!("expected texture 7");
        };
        assert_eq!((t.width, t.height, t.format), (4, 2, TexelFormat::Rgba8));
        let expect = CookedTexture::from_data(&req.decode(&dir).unwrap());
        assert_eq!(*t, expect, "the same levels as decoding in turn");
        assert_eq!(t.mips.len(), 3, "4x2, 2x1, 1x1");
    }

    // M11-ASY-04: a removed or re-requested texture's old load is dropped; a bad file is an error.
    #[test]
    fn stale_loads_are_dropped_and_bad_files_report_errors() {
        let dir = folder("stale");
        let mut loads = Loads::default();
        loads.texture(1, dir.clone(), request("t.png"));
        loads.cancel_texture(1);
        loads.texture(2, dir.clone(), request("t.png"));
        loads.texture(2, dir.clone(), request("t.png"));
        loads.texture(3, dir.clone(), request("bad.png"));
        let done = wait(&mut loads);
        let ids: Vec<(u32, bool)> = done
            .iter()
            .map(|d| match d {
                Done::Texture(id, r) => (*id, r.is_ok()),
                Done::Model(..) => panic!("no models here"),
            })
            .collect();
        assert!(!ids.iter().any(|(id, _)| *id == 1), "cancelled: {ids:?}");
        assert_eq!(
            ids.iter().filter(|(id, _)| *id == 2).count(),
            1,
            "only the latest"
        );
        assert!(ids.contains(&(3, false)));
    }

    // M11-ASY-05: finished textures go up within the frame's budget, the rest the next frame.
    #[test]
    fn uploads_keep_to_the_budget() {
        let big = |id| {
            Done::Texture(
                id,
                Ok(CookedTexture {
                    width: 2048,
                    height: 2048,
                    format: TexelFormat::Rgba8,
                    srgb: true,
                    mips: vec![vec![0; 2048 * 2048 * 4]],
                    filter: TextureFilter::default(),
                    wrap: TextureWrap::default(),
                    anisotropy: 1,
                }),
            )
        };
        let mut loads = Loads::default();
        // 16 MB each: four fit in 64 MB.
        loads.ready.extend((0..6).map(big));
        assert_eq!(loads.take().len(), 4);
        assert_eq!(loads.take().len(), 2);
        assert!(loads.take().is_empty());
    }

    // M11-ASY-06: the placeholder is one flat texel of the right kind.
    #[test]
    fn placeholders_are_flat_grey_or_a_flat_normal() {
        assert_eq!(request("a.png").placeholder().rgba, [128, 128, 128, 255]);
        let data = TextureRequest {
            srgb: false,
            ..request("n.png")
        };
        assert_eq!(data.placeholder().rgba, [128, 128, 255, 255]);
    }
}
