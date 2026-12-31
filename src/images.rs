//! Decoders consume local bytes only. The UI receives raster tiles or an inert SVG tree.
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

pub const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "tif", "tiff", "heif", "heic", "avif",
    "svg",
];
const MAX_SIDE: u32 = 16384;
const MAX_PIXELS: u64 = 64_000_000;
const MAX_BYTES: u64 = 100_000_000;
pub const INVALID: &str = "画像を読み込めません。形式とファイルの内容を確認してください。";
const LIMIT: &str = "一辺16,384ピクセル、合計6,400万画素以下の画像を選んでください。";

pub fn validate(w: u32, h: u32) -> Result<(), &'static str> {
    if w == 0 || h == 0 || w.max(h) > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS {
        Err(LIMIT)
    } else {
        Ok(())
    }
}

pub fn convert_icc(rgba: &mut RgbaImage, profile: &[u8]) {
    use moxcms::{ColorProfile, Layout};
    let Ok(src) = ColorProfile::new_from_slice(profile) else {
        return;
    };
    let Ok(transform) = src.create_transform_8bit(
        Layout::Rgba,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        Default::default(),
    ) else {
        return;
    };
    let stride = rgba.width() as usize * 4;
    let mut row = vec![0; stride];
    for pixels in rgba.as_mut().chunks_exact_mut(stride) {
        if transform.transform(pixels, &mut row).is_ok() {
            pixels.copy_from_slice(&row);
        }
    }
}

pub struct Decoded {
    pub resolution: [u32; 2],
    pub preview: egui::ColorImage,
    pub tiles: Vec<([u32; 2], egui::ColorImage)>,
    pub vector: Option<Arc<Vector>>,
}

pub struct Vector(usvg::Tree);
impl Vector {
    pub fn render(&self, size: [u32; 2], scale: f32, offset: [f32; 2]) -> Option<egui::ColorImage> {
        let [w, h] = size;
        validate(w, h).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
        let transform = tiny_skia::Transform::from_row(scale, 0., 0., scale, offset[0], offset[1]);
        resvg::render(&self.0, transform, &mut pixmap.as_mut());
        Some(egui::ColorImage::from_rgba_premultiplied(
            [w as usize, h as usize],
            pixmap.data(),
        ))
    }
}

fn vector(data: &[u8]) -> Result<Decoded, &'static str> {
    let mut options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let text = std::str::from_utf8(data).map_err(|_| INVALID)?;
    if text.contains("<!DOCTYPE") {
        return Err(INVALID);
    }
    if text.contains("<text") {
        options.fontdb_mut().load_system_fonts();
    }
    let tree = usvg::Tree::from_str(text, &options).map_err(|_| INVALID)?;
    let size = tree.size().to_int_size();
    let (w, h) = (size.width(), size.height());
    validate(w, h)?;
    let vector = Arc::new(Vector(tree));
    let scale = 96. / w.max(h) as f32;
    let preview = vector
        .render(
            [
                (w as f32 * scale).ceil() as u32,
                (h as f32 * scale).ceil() as u32,
            ],
            scale,
            [0.; 2],
        )
        .ok_or(INVALID)?;
    Ok(Decoded {
        resolution: [w, h],
        preview,
        tiles: vec![],
        vector: Some(vector),
    })
}

fn raster(data: &[u8]) -> Result<RgbaImage, &'static str> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| INVALID)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
    let (w, h) = decoder.dimensions();
    validate(w, h)?;
    let orientation = decoder.orientation().map_err(|_| INVALID)?;
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba8();
    if let Some(icc) = icc {
        convert_icc(&mut pixels, &icc);
    }
    Ok(pixels)
}

fn color(p: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([p.width() as usize, p.height() as usize], p.as_raw())
}

pub fn decode(path: &Path, limit: u32) -> Result<Decoded, &'static str> {
    let missing = "ファイルを開けません。場所と権限を確認してください。";
    let file = std::fs::File::open(path).map_err(|_| missing)?;
    let meta = file.metadata().map_err(|_| missing)?;
    let too_large = "100 MB以下の画像ファイルを選んでください。";
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(too_large);
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| missing)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(too_large);
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let pixels = match ext.as_str() {
        "svg" => return vector(&data),
        "avif" | "heic" | "heif" => crate::platform::modern_image(&data)?,
        _ => raster(&data)?,
    };
    let (w, h) = pixels.dimensions();
    let side = limit.max(1);
    let mut tiles = vec![];
    for y in (0..h).step_by(side as usize) {
        for x in (0..w).step_by(side as usize) {
            let piece = if w.max(h) <= side {
                color(&pixels)
            } else {
                color(
                    &image::imageops::crop_imm(&pixels, x, y, (w - x).min(side), (h - y).min(side))
                        .to_image(),
                )
            };
            tiles.push(([x, y], piece));
        }
    }
    let ratio = (96. / w.max(h) as f32).min(1.);
    let preview = color(&image::imageops::thumbnail(
        &pixels,
        ((w as f32 * ratio) as u32).max(1),
        ((h as f32 * ratio) as u32).max(1),
    ));
    Ok(Decoded {
        resolution: [w, h],
        preview,
        tiles,
        vector: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiles_preserve_all_pixels_and_missing_files_are_recoverable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        let image = RgbaImage::from_pixel(3, 2, image::Rgba([240, 80, 0, 128]));
        image.save(&path).unwrap();
        let decoded = decode(&path, 2).unwrap();
        assert_eq!(decoded.resolution, [3, 2]);
        assert_eq!(decoded.tiles.len(), 2);
        assert_eq!(decoded.tiles[1].0, [2, 0]);
        assert_eq!(decoded.tiles[1].1.resolution(), [1, 2]);
        assert!(decode(&dir.path().join("absent.png"), 2).is_err());
        assert!(validate(16385, 1).is_err());
        assert!(validate(8001, 8000).is_err());
    }
    #[test]
    fn svg_is_rerendered_and_external_images_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private.png");
        RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let doc = format!(
            r#"<svg width="4" height="4" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image width="4" height="4" xlink:href="{}"/><rect width="1" height="1" fill="blue"/></svg>"#,
            path.display()
        );
        let tree = vector(doc.as_bytes()).unwrap().vector.unwrap();
        let pixels = tree.render([8, 8], 2., [0., 0.]).unwrap();
        assert_eq!(pixels.pixels()[1], egui::Color32::BLUE);
        assert_eq!(pixels.pixels()[63], egui::Color32::TRANSPARENT);
    }
}
