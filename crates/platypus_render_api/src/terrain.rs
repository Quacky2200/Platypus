// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Terrain` (`M11-TER-*`): ground from a grid of heights. It is TypeScript (`terrain_facade.ts`,
//! compiled with a game that uses it): chunks of mesh made from the heights (each with levels of
//! detail), a heightfield collider of the same grid and a `Material` on the engine's shader
//! `builtin:terrain` (`platypus_render`'s `world/builtin/terrain.wgsl`: sand, grass, rock and snow
//! by height and slope, or painted splat layers). The natives here read what the facade can't:
//! a heightmap image's pixels, and a `.terrain` file's text.

use ts_api::ts_api;

/// The image `bytes` (PNG or JPEG; 16-bit grey keeps its precision) as heights from 0 to 1,
/// sampled bilinearly at a grid of `columns + 1` by `rows + 1` points spanning it, row by row;
/// why not when it can't be read.
pub fn heights_from_image(bytes: &[u8], columns: usize, rows: usize) -> Result<Vec<f64>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let grey = img.to_luma16();
    let (w, h) = grey.dimensions();
    if w == 0 || h == 0 {
        return Err("the image is empty".into());
    }
    let at = |x: u32, y: u32| f64::from(grey.get_pixel(x.min(w - 1), y.min(h - 1)).0[0]) / 65535.0;
    let mut out = Vec::with_capacity((columns + 1) * (rows + 1));
    for j in 0..=rows {
        for i in 0..=columns {
            // The grid's corners on the image's corner pixels.
            let fx = i as f64 / columns.max(1) as f64 * f64::from(w - 1);
            let fy = j as f64 / rows.max(1) as f64 * f64::from(h - 1);
            let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
            let (tx, ty) = (fx - fx.floor(), fy - fy.floor());
            let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
            let bottom = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
            out.push(top * (1.0 - ty) + bottom * ty);
        }
    }
    Ok(out)
}

/// The facade's natives.
#[ts_api(namespace = "TerrainCore", facade = "terrain_facade.ts")]
pub mod terrain_core_api {
    /// The facade's version.
    #[hidden]
    pub fn version() -> f64 {
        2.0
    }

    /// The heightmap image at asset path `src` as heights from 0 to 1 at `columns + 1` by
    /// `rows + 1` grid points, row by row; empty when it can't be read (a warning says why).
    #[hidden]
    pub fn heightmap(src: &str, columns: f64, rows: f64) -> Vec<f64> {
        let read = platypus_core::read_asset(std::path::Path::new("."), src)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                super::heights_from_image(&b, columns.max(1.0) as usize, rows.max(1.0) as usize)
            });
        read.unwrap_or_else(|e| {
            eprintln!("Terrain heightmap {src}: {e}");
            Vec::new()
        })
    }

    /// The text of the asset at `src` ("" when it can't be read).
    #[hidden]
    pub fn read_text(src: &str) -> String {
        platypus_core::read_asset(std::path::Path::new("."), src)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-TER-02
    #[test]
    fn a_heightmap_image_becomes_grid_heights_from_0_to_1() {
        // A 3 x 2 grey image: black, mid grey, white across the top; white across the bottom.
        let mut img = image::GrayImage::new(3, 2);
        for (x, v) in [0u8, 128, 255].into_iter().enumerate() {
            img.put_pixel(x as u32, 0, image::Luma([v]));
            img.put_pixel(x as u32, 1, image::Luma([255]));
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        // Two columns and one row of cells: the points sit on the pixels.
        let h = heights_from_image(&png, 2, 1).unwrap();
        assert_eq!(h.len(), 6);
        assert!(h[0].abs() < 1e-9 && (h[2] - 1.0).abs() < 1e-9);
        assert!((h[1] - 128.0 / 255.0).abs() < 1e-3, "{}", h[1]);
        assert!(h[3..].iter().all(|v| (v - 1.0).abs() < 1e-9));
        // Four columns: the points between pixels blend them.
        let h = heights_from_image(&png, 4, 1).unwrap();
        assert!((h[1] - 64.0 / 255.0).abs() < 2e-3, "{}", h[1]);
        assert!(heights_from_image(b"not an image", 2, 2).is_err());
    }
}
