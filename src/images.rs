//! File decoding is independent of the renderer and the file picker.
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};
use std::path::Path;

pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"];
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 64_000_000;
const MAX_BYTES: u64 = 100_000_000;

pub fn decode(path: &Path, texture_limit: u32) -> Result<RgbaImage, &'static str> {
    let missing = "ファイルを開けません。場所と権限を確認してください。";
    let invalid = "読み込めない画像です。形式とファイルの内容を確認してください。";
    let file = std::fs::File::open(path).map_err(|_| missing)?;
    let metadata = file.metadata().map_err(|_| missing)?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err("100 MB以下の画像ファイルを選んでください。");
    }
    let mut reader = ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .map_err(|_| invalid)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| invalid)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("画像の寸法を確認してください。上限は6,400万画素です。");
    }
    if w.max(h) > texture_limit {
        return Err("この端末で表示できる画像サイズを超えています。");
    }
    let orientation = decoder.orientation().map_err(|_| invalid)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| invalid)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_png_and_enforce_gpu_limit() {
        let path = std::env::temp_dir().join(format!("viewer-test-{}.png", std::process::id()));
        let original = RgbaImage::from_pixel(3, 2, image::Rgba([240, 80, 0, 128]));
        original.save(&path).unwrap();
        assert_eq!(decode(&path, 4).unwrap(), original);
        assert!(decode(&path, 2).is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(decode(&path, 4).is_err());
    }
}
