use std::{io::Cursor, path::Path, sync::Arc};

use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, ImageResult,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{Error, Result};

/// How many images one message can carry.
pub const MAX_COUNT: usize = 8;
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_SIDE: u32 = 3200;

/// A picture as it was when it was attached, in a format and size T3 Code accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatImage {
    pub name: String,
    pub mime_type: &'static str,
    pub data: Arc<[u8]>,
}

impl ChatImage {
    pub fn new(data: &[u8], name: &str) -> Result<Self> {
        let reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok();
        let opened = reader.and_then(|reader| Some((reader.format()?, reader.into_decoder().ok()?)));
        let Some((format, mut decoder)) = opened else {
            return Err(Error::new(format!("I couldn’t open {name} as an image.")));
        };
        let base: String = stem(name).graphemes(true).take(120).collect();
        let keep = |data: &[u8], suffix, mime_type| Self { name: format!("{base}.{suffix}"), mime_type, data: data.into() };
        // Keep supported images intact. Clipboard TIFFs and large screenshots need a format and
        // size the T3 Code attachment API accepts.
        if data.len() <= MAX_BYTES {
            match format {
                ImageFormat::Png => return Ok(keep(data, "png", "image/png")),
                ImageFormat::Jpeg => return Ok(keep(data, "jpeg", "image/jpeg")),
                ImageFormat::Gif => return Ok(keep(data, "gif", "image/gif")),
                ImageFormat::WebP => return Ok(keep(data, "webp", "image/webp")),
                _ => {}
            }
        }

        // A big Mac screenshot is in the colors of its screen, so the profile goes along. The image crate
        // doesn't find the one in most TIFFs.
        let profile = decoder.icc_profile().ok().flatten();
        let Ok(picture) = upright(decoder) else {
            return Err(Error::new(format!("I couldn’t read {name}.")));
        };
        let profile = profile.filter(|profile| picture.color().has_color() && profile.get(16..20) == Some(b"RGB "));
        let mut png = vec![];
        let mut writer = PngEncoder::new(&mut png);
        if let Some(profile) = &profile {
            _ = writer.set_icc_profile(profile.clone());
        }
        if picture.write_with_encoder(writer).is_ok() && png.len() <= MAX_BYTES {
            return Ok(keep(&png, "png", "image/png"));
        }
        let mut jpeg = vec![];
        let mut writer = JpegEncoder::new(&mut jpeg);
        if let Some(profile) = profile {
            _ = writer.set_icc_profile(profile);
        }
        if on_white(picture).write_with_encoder(writer).is_ok() && jpeg.len() <= MAX_BYTES {
            return Ok(keep(&jpeg, "jpg", "image/jpeg"));
        }
        Err(Error::new("Try a smaller image. T3 Code accepts up to 10 MB per image."))
    }
}

/// The file name without its extension. What follows the last dot is no extension when it has a space in it.
fn stem(name: &str) -> &str {
    let file = Path::new(name).file_name().and_then(|file| file.to_str()).unwrap_or("Image");
    match file.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() && !extension.contains(' ') => stem,
        _ => file,
    }
}

fn upright(mut decoder: impl ImageDecoder) -> ImageResult<DynamicImage> {
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    if picture.width().max(picture.height()) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle);
    }
    Ok(picture)
}

/// JPEG has no transparency.
fn on_white(picture: DynamicImage) -> DynamicImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8().into();
    }
    let mut picture = picture.to_rgba8();
    for pixel in picture.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for color in &mut pixel.0[..3] {
            *color = ((u32::from(*color) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
    }
    DynamicImage::from(picture).to_rgb8().into()
}
