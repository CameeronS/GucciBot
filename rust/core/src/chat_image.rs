use std::{io::Cursor, path::Path, sync::Arc};

use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, ImageResult,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{Error, Result};

/// How many attachments one message can carry, including mixed images and videos.
pub const MAX_COUNT: usize = 8;
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_SIDE: u32 = 3200;
pub const VIDEO_NEEDS_GEMINI: &str = "Videos require a direct Gemini chat in Antigravity. Switch chats or remove the video.";

/// A snapshot of a chat attachment. Videos keep their original bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatImage {
    pub name: String,
    pub mime_type: &'static str,
    pub data: Arc<[u8]>,
}

impl ChatImage {
    pub fn is_video(&self) -> bool {
        self.mime_type.starts_with("video/")
    }

    /// Check before reading a file from disk. Large images can be resized, videos cannot.
    pub fn check_size(name: &str, bytes: u64) -> Result<()> {
        if bytes > MAX_BYTES as u64 && video_name(name) {
            return Err(Error::new(format!("{name} is too large. Choose a video up to 10 MB.")));
        }
        Ok(())
    }

    pub fn new(data: &[u8], name: &str) -> Result<Self> {
        let base: String = stem(name).graphemes(true).take(120).collect();
        let keep = |data: &[u8], suffix, mime_type| Self { name: format!("{base}.{suffix}"), mime_type, data: data.into() };
        if video_name(name) {
            Self::check_size(name, data.len() as u64)?;
            let (suffix, mime_type) = video_format(data).ok_or_else(|| {
                Error::new(format!("I couldn’t open {name} as a video. Choose a MOV or MP4 with a video track."))
            })?;
            return Ok(keep(data, suffix, mime_type));
        }
        let reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok();
        let opened = reader.and_then(|reader| Some((reader.format()?, reader.into_decoder().ok()?)));
        let Some((format, mut decoder)) = opened else {
            return Err(Error::new(format!("I couldn’t open {name} as an image.")));
        };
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

fn video_name(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mov") || ext.eq_ignore_ascii_case("mp4"))
}

fn video_format(mut data: &[u8]) -> Option<(&'static str, &'static str)> {
    // Both containers use the same boxes. The major brand distinguishes QuickTime from MPEG-4.
    let format = match data.get(4..12)? {
        b"ftypqt  " => ("mov", "video/quicktime"),
        b"ftypisom" | b"ftypmp41" | b"ftypmp42" | b"ftypavc1" | b"ftypM4V " => ("mp4", "video/mp4"),
        [b'f', b't', b'y', b'p', b'i', b's', b'o', b'1'..=b'9'] => ("mp4", "video/mp4"),
        _ => return None,
    };
    let length = data.len() as u64;
    let movie = mp4parse::read_mp4(&mut data).ok()?;
    movie
        .tracks
        .iter()
        .any(|track| {
            track.track_type == mp4parse::TrackType::Video
                && track
                    .stco
                    .as_ref()
                    .is_some_and(|chunks| !chunks.offsets.is_empty() && chunks.offsets.iter().all(|&at| at < length))
        })
        .then_some(format)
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

#[cfg(test)]
mod tests {
    use super::*;

    const MOV: &[u8] = include_bytes!("../tests/fixtures/sample.mov");
    const MP4: &[u8] = include_bytes!("../tests/fixtures/sample.mp4");

    #[test]
    fn keeps_video_bytes_and_detects_the_container() {
        for (data, name, expected, mime_type) in [
            (MOV, "My clip.MOV", "My clip.mov", "video/quicktime"),
            (MP4, "clip.mp4", "clip.mp4", "video/mp4"),
            (MOV, "renamed.mp4", "renamed.mov", "video/quicktime"),
        ] {
            let video = ChatImage::new(data, name).unwrap();
            assert!(video.is_video());
            assert_eq!(video.name, expected);
            assert_eq!(video.mime_type, mime_type);
            assert_eq!(&*video.data, data);
        }
    }

    #[test]
    fn rejects_broken_audio_only_and_oversize_movies() {
        for data in [MOV, MP4] {
            let mut audio = data.to_vec();
            let at = audio.windows(4).position(|w| w == b"hdlr").unwrap() + 12;
            audio[at..at + 4].copy_from_slice(b"soun");
            for bad in [&audio[..], &data[..24], &data[..data.len() - 1], b"not a movie"] {
                assert!(ChatImage::new(bad, "clip.mp4").is_err());
            }
        }
        let mut large = MP4.to_vec();
        large.resize(MAX_BYTES + 1, 0);
        assert!(ChatImage::new(&large, "clip.MP4").unwrap_err().to_string().contains("10 MB"));
    }
}
