//! How the bots look.

use std::{
    f32::consts::FRAC_PI_2,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, OnceLock},
    time::Duration,
};

use guccibot_core::{
    Error, Result,
    roster::{Appearance, COLORS, Profile, SHAPES},
};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage, imageops::FilterType};
use resvg::{
    tiny_skia::{
        Color, ColorU8, FillRule, GradientStop, IntSize, LinearGradient, Mask, Paint, Path as Shape, PathBuilder, Pixmap,
        PixmapPaint, Point, SpreadMode, Transform,
    },
    usvg,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::settings::write_whole;

/// What the bot writes to get its own face back.
pub const ORIGINAL: &str = "original";

/// The same artwork as the web views, with positions in percents of the body.
#[derive(Deserialize)]
struct Catalog {
    shapes: [Features; SHAPES],
}

#[derive(Deserialize)]
struct Features {
    eyes: [(f32, f32); 2],
    radius: f32,
}

/// GucciBot's own face, for its icon.
#[cfg(debug_assertions)]
#[derive(Deserialize)]
struct AppCatalog {
    colors: Vec<Swatch>,
    app: Face,
    eyes: String,
    smile: String,
}

#[cfg(debug_assertions)]
#[derive(Deserialize)]
struct Swatch {
    fill: String,
}

#[cfg(debug_assertions)]
#[derive(Deserialize)]
struct Face {
    y: u32,
    body: String,
    shade: String,
    shine: String,
}

const CATALOG_JSON: &str = include_str!("../../ui/faces.json");
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| serde_json::from_str(CATALOG_JSON).expect("invalid face catalog"));

/// The bodies that look/faces.mjs made, in the order of the shapes and then of the colors.
static BODIES: [[&[u8]; COLORS]; SHAPES] = {
    macro_rules! bodies {
        ($($shape:literal)*) => { [$(in_colors!($shape, 0 1 2 3 4 5 6 7 8 9 10 11 12)),*] };
    }
    macro_rules! in_colors {
        ($shape:literal, $($color:literal)*) => {
            [$(include_bytes!(concat!("../../ui/faces/", $shape, "-", $color, ".webp"))),*]
        };
    }
    bodies!(0 1 2 3 4 5 6 7 8 9 10 11)
};

/// As large as the bodies are.
const FACE_SIDE: u32 = 288;

fn render(Appearance { shape, color }: Appearance) -> Option<Arc<[u8]>> {
    let mut face = Picture::open(BODIES[shape][color])?.draw(FACE_SIDE, Fit::Whole)?;
    let Features { eyes, radius } = &CATALOG.shapes[shape];
    let eyes = eyes.map(|(x, y)| format!(r##"<use href="#eye" transform="translate({x} {y}) scale({radius})"/>"##)).concat();
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <defs>
                <radialGradient id="shadow"><stop offset=".72" stop-opacity=".42"/><stop offset="1" stop-opacity="0"/></radialGradient>
                <radialGradient id="glass" cx=".47" cy=".55" r=".58">
                    <stop stop-color="#020203"/><stop offset=".62" stop-color="#060506"/><stop offset=".81" stop-color="#121113"/>
                    <stop offset=".9" stop-color="#030307"/><stop offset="1" stop-color="#565461"/>
                </radialGradient>
                <g id="eye">
                    <circle cy=".08" r="1.28" fill="url(#shadow)"/>
                    <circle r="1" fill="url(#glass)"/>
                    <ellipse cx="-.38" cy="-.49" rx=".26" ry=".19" transform="rotate(-38 -.38 -.49)" fill="white"/>
                </g>
            </defs>
            {eyes}
        </svg>"##
    );
    let eyes = Picture::open(svg.as_bytes())?.draw(FACE_SIDE, Fit::Whole)?;
    face.draw_pixmap(0, 0, eyes.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    face.encode_png().ok().map(Into::into)
}

/// Draws GucciBot's own icon into the folder: icon.png for the Mac and icon.ico for Windows. Each size comes from the
/// drawing itself, so the small ones stay sharp.
#[cfg(debug_assertions)]
pub fn make_app_icons(folder: &Path) -> std::io::Result<()> {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
    };
    let AppCatalog { colors, app: Face { y, body, shade, shine }, eyes, smile } = serde_json::from_str(CATALOG_JSON)?;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <path d="{body}" fill="{}"/>
            <path d="{shade}" fill="#22164d" opacity=".12"/>
            <path d="{shine}" fill="white" opacity=".33"/>
            <g transform="translate(0 {y})">
                <path d="{eyes}" fill="white"/>
                <path d="{smile}" fill="none" stroke="white" stroke-width="3.8" stroke-linecap="round"/>
            </g>
        </svg>"##,
        colors[0].fill
    );
    let draw = |side| {
        let drawn = Picture::open(svg.as_bytes()).and_then(|it| it.draw(side, Fit::Whole)?.encode_png().ok());
        drawn.ok_or_else(|| std::io::Error::other("couldn't draw the icon"))
    };
    fs::write(folder.join("icon.png"), draw(512)?)?;
    let frames = [16, 20, 24, 32, 40, 48, 64, 256]
        .map(|side| IcoFrame::with_encoded(draw(side)?, side, side, ExtendedColorType::Rgba8).map_err(std::io::Error::other));
    let frames = frames.into_iter().collect::<std::io::Result<Vec<_>>>()?;
    IcoEncoder::new(fs::File::create(folder.join("icon.ico"))?).encode_images(&frames).map_err(std::io::Error::other)
}

const SIDE: u32 = 1024;
const MAX_BYTES: usize = 20_000_000;

fn unusable<E>(_: E) -> Error {
    Error::new("I couldn't use that picture as an icon.")
}

/// Gets a picture from a web address, or from a file in one of the folders, and makes an icon of it.
pub async fn get(place: &str, folders: &[PathBuf]) -> Result<Vec<u8>> {
    let data = if place.contains("://") {
        download(place).await?
    } else {
        let files: Vec<_> = folders.iter().map(|folder| folder.join(place)).collect();
        let file = files.iter().find(|file| file.exists()).or(files.first()).ok_or_else(|| unusable(()))?;
        fs::read(file).map_err(unusable)?
    };
    super::elsewhere(move || make(&data)).await
}

async fn download(address: &str) -> Result<Vec<u8>> {
    let http = reqwest::Client::builder().https_only(true).user_agent("GucciBot").timeout(Duration::from_secs(15));
    let http = http.build().map_err(unusable)?;
    let mut response = http.get(address).send().await.map_err(unusable)?;
    if response.status() != 200 {
        return Err(unusable(()));
    }
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await.map_err(unusable)? {
        data.extend_from_slice(&chunk);
        if data.len() >= MAX_BYTES {
            return Err(unusable(()));
        }
    }
    Ok(data)
}

/// A picture that reaches all four edges becomes the whole icon. Anything else, such as an animal on a clear
/// background, goes on a light tile so it shows up on any background. The result is a PNG.
fn make(data: &[u8]) -> Result<Vec<u8>> {
    let picture = Some(data).filter(|data| data.len() < MAX_BYTES).and_then(Picture::open).ok_or_else(|| unusable(()))?;
    draw(&picture).ok_or_else(|| unusable(()))
}

fn draw(picture: &Picture) -> Option<Vec<u8>> {
    let probe = picture.draw(32, Fit::Stretch)?;
    let is_full = [(1, 16), (30, 16), (16, 1), (16, 30)].iter().all(|(x, y)| probe.pixel(*x, *y).unwrap().alpha() > 229);

    // Leave the same margin as other icons in the Dock.
    let edge = SIDE as f32 * 0.08;
    let side = SIDE as f32 - edge * 2.;
    let tile = tile(edge, side)?;
    let mut icon = Pixmap::new(SIDE, SIDE)?;
    let room = if is_full {
        side
    } else {
        let light = [(0., 255), (1., 224)].map(|(at, gray)| GradientStop::new(at, Color::from_rgba8(gray, gray, gray, 255)));
        let (top, bottom) = (Point::from_xy(0., edge), Point::from_xy(0., edge + side));
        let shader = LinearGradient::new(top, bottom, light.to_vec(), SpreadMode::Pad, Transform::identity())?;
        icon.fill_path(&tile, &Paint { shader, ..Paint::default() }, FillRule::Winding, Transform::identity(), None);
        side * 0.7
    };
    let drawn = picture.draw(room.ceil() as u32, if is_full { Fit::Fill } else { Fit::Whole })?;
    let start = ((SIDE - drawn.width()) / 2) as i32;
    let mut clip = Mask::new(SIDE, SIDE)?;
    clip.fill_path(&tile, FillRule::Winding, true, Transform::identity());
    icon.draw_pixmap(start, start, drawn.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&clip));
    icon.encode_png().ok()
}

/// A square whose corners bend gradually, the way the system's own icons do.
fn tile(edge: f32, side: f32) -> Option<Shape> {
    /// Control points measured from the corner in units of its radius.
    const BENDS: [[(f32, f32); 3]; 3] = [
        [(1.088493, 0.), (0.868407, 0.), (0.631494, 0.074911)],
        [(0.372824, 0.16906), (0.16906, 0.372824), (0.074911, 0.631494)],
        [(0., 0.868407), (0., 1.088493), (0., 1.528665)],
    ];
    let (radius, half) = (side * 0.26, side / 2.);
    let mut shape = PathBuilder::new();
    for corner in 0..4 {
        // Draws the top right corner, turned a quarter further each time.
        let (sin, cos) = (corner as f32 * FRAC_PI_2).sin_cos();
        let at = |(x, y): (f32, f32)| {
            let (x, y) = (half - x * radius, y * radius - half);
            (edge + half + x * cos - y * sin, edge + half + x * sin + y * cos)
        };
        let start = at((1.528665, 0.));
        if corner == 0 {
            shape.move_to(start.0, start.1)
        } else {
            shape.line_to(start.0, start.1)
        }
        for [a, b, c] in BENDS.map(|bend| bend.map(at)) {
            shape.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        }
    }
    shape.close();
    shape.finish()
}

enum Picture {
    Pixels(DynamicImage),
    Drawing(Box<usvg::Tree>),
}

/// How a picture goes in a square.
#[derive(Clone, Copy)]
enum Fit {
    Stretch,
    /// What sticks out is cut off.
    Fill,
    /// All of it shows, with room left over.
    Whole,
}

impl Picture {
    fn open(data: &[u8]) -> Option<Self> {
        let reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
        if reader.format().is_some() {
            let mut decoder = reader.into_decoder().ok()?;
            let orientation = decoder.orientation().ok()?;
            let mut picture = DynamicImage::from_decoder(decoder).ok()?;
            picture.apply_orientation(orientation);
            return Some(Self::Pixels(picture));
        }
        // It only looks for the computer's fonts when a drawing has words.
        let fonts = usvg::FontdbResolver::system();
        let resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
        let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers).ok()?;
        Some(Self::Drawing(Box::new(tree)))
    }

    fn draw(&self, side: u32, fit: Fit) -> Option<Pixmap> {
        let room = side as f32;
        match self {
            Self::Drawing(tree) => {
                let (width, height) = (tree.size().width(), tree.size().height());
                let (x, y) = (room / width, room / height);
                let (x, y) = match fit {
                    Fit::Stretch => (x, y),
                    Fit::Fill => (x.max(y), x.max(y)),
                    Fit::Whole => (x.min(y), x.min(y)),
                };
                let place = Transform::from_row(x, 0., 0., y, (room - width * x) / 2., (room - height * y) / 2.);
                let mut drawn = Pixmap::new(side, side)?;
                resvg::render(tree, place, &mut drawn.as_mut());
                Some(drawn)
            }
            Self::Pixels(picture) => {
                let (width, height) = (picture.width(), picture.height());
                let scaled = match fit {
                    Fit::Stretch => picture.resize_exact(side, side, FilterType::Triangle),
                    Fit::Whole => picture.resize(side, side, FilterType::CatmullRom),
                    Fit::Fill => {
                        // Cut off first, or a very long picture would become a huge one.
                        let middle = width.min(height);
                        let part = picture.crop_imm((width - middle) / 2, (height - middle) / 2, middle, middle);
                        part.resize_exact(side, side, FilterType::CatmullRom)
                    }
                };
                let (x, y) = ((side - scaled.width()) / 2, (side - scaled.height()) / 2);
                let mut whole = RgbaImage::new(side, side);
                image::imageops::replace(&mut whole, &scaled.to_rgba8(), x.into(), y.into());
                let pixels = whole.pixels().flat_map(|pixel| {
                    let [r, g, b, a] = pixel.0;
                    let color = ColorU8::from_rgba(r, g, b, a).premultiply();
                    [color.red(), color.green(), color.blue(), color.alpha()]
                });
                Pixmap::from_vec(pixels.collect(), IntSize::from_wh(side, side)?)
            }
        }
    }
}

/// Stands for a picture, to tell whether it's still the same one.
pub fn mark(png: &[u8]) -> u32 {
    let hash = Sha256::digest(png);
    u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]])
}

/// A smaller copy of an icon, for the user's other computers. Big enough for the Dock.
pub fn small(png: &[u8]) -> Option<Vec<u8>> {
    let picture = image::load_from_memory(png).ok()?;
    let small = if picture.width() > 256 { picture.resize(256, 256, FilterType::CatmullRom) } else { picture };
    let mut data = vec![];
    small.write_to(&mut Cursor::new(&mut data), ImageFormat::Png).ok()?;
    Some(data)
}

/// The bot's own face.
pub fn face(bot: &Profile) -> Option<Arc<[u8]>> {
    type Cached = OnceLock<Option<Arc<[u8]>>>;
    static FACES: [[Cached; COLORS]; SHAPES] = [const { [const { OnceLock::new() }; COLORS] }; SHAPES];
    let appearance = bot.appearance();
    FACES[appearance.shape][appearance.color].get_or_init(|| render(appearance)).clone()
}

/// A small picture of the bot for T3 Code, saved in its folder. The file name depends on the picture, because T3 Code
/// holds on to one it has seen.
pub fn save_face(bot: &Profile, icon: Option<&[u8]>, folder: &Path) -> Result<String> {
    let original;
    let png = match icon {
        Some(custom) => custom,
        None => {
            original = face(bot).ok_or_else(|| unusable(()))?;
            &original
        }
    };
    let picture = image::load_from_memory(png).map_err(unusable)?;
    let mut png = vec![];
    let small = picture.resize(128, 128, FilterType::CatmullRom);
    small.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).map_err(unusable)?;
    let name = format!("face-{:08x}.png", mark(&png));
    let cannot_save = |error: std::io::Error| Error::new(error.to_string());
    write_whole(&folder.join(&name), &png).map_err(cannot_save)?;
    for old in fs::read_dir(folder).map_err(cannot_save)?.flatten().map(|entry| entry.file_name()) {
        let old = old.to_string_lossy();
        if old.starts_with("face-") && old.ends_with(".png") && old != name {
            _ = fs::remove_file(folder.join(&*old));
        }
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_without_a_shape_gets_the_artwork_of_its_color() {
        let catalog: serde_json::Value = serde_json::from_str(CATALOG_JSON).unwrap();
        for (color, shape) in guccibot_core::roster::SHAPE_FOR.into_iter().enumerate() {
            assert_eq!(catalog["colors"][color]["art"], catalog["shapes"][shape]["name"]);
        }
        assert_eq!(catalog["colors"].as_array().unwrap().len(), COLORS);
    }

    #[test]
    fn every_face_has_its_own_png_and_is_reused() {
        let draw_all = |shape| {
            let mut bot = Profile::new("Max", "Alfie");
            (0..COLORS).map(move |color| {
                bot.choose_appearance(Appearance { shape, color });
                let png = face(&bot).unwrap();
                assert!(Arc::ptr_eq(&png, &face(&bot).unwrap()));
                let image = Pixmap::decode_png(&png).unwrap();
                assert_eq!(image.pixel(0, 0).unwrap().alpha(), 0);
                assert_eq!(image.pixel(FACE_SIDE / 2, FACE_SIDE / 2).unwrap().alpha(), 255);
                mark(&png)
            })
        };
        let marks: std::collections::HashSet<_> = std::thread::scope(|scope| {
            let shapes: Vec<_> = (0..SHAPES).map(|shape| scope.spawn(move || draw_all(shape).collect::<Vec<_>>())).collect();
            shapes.into_iter().flat_map(|shape| shape.join().unwrap()).collect()
        });
        assert_eq!(marks.len(), SHAPES * COLORS);
    }

    fn icon(data: &[u8]) -> Pixmap {
        Pixmap::decode_png(&make(data).unwrap()).unwrap()
    }

    /// A picture in one color, with clear pixels around it.
    fn png(width: u32, height: u32, edge: u32) -> Vec<u8> {
        let picture = RgbaImage::from_fn(width, height, |x, y| {
            let is_inside = (edge..width - edge).contains(&x) && (edge..height - edge).contains(&y);
            image::Rgba(if is_inside { [200, 30, 30, 255] } else { [0; 4] })
        });
        let mut data = vec![];
        picture.write_to(&mut Cursor::new(&mut data), ImageFormat::Png).unwrap();
        data
    }

    fn color(icon: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let color = icon.pixel(x, y).unwrap();
        [color.red(), color.green(), color.blue(), color.alpha()]
    }

    #[test]
    fn a_full_picture_becomes_the_whole_tile() {
        for data in [png(40, 40, 0), png(2000, 4, 0)] {
            let icon = icon(&data);
            assert_eq!((icon.width(), icon.height()), (1024, 1024));
            for (x, y) in [(512, 512), (90, 512), (512, 90), (930, 512), (512, 930)] {
                assert_eq!(color(&icon, x, y), [200, 30, 30, 255], "{x} {y}");
            }
            // Outside the tile, and in each of its corners.
            for (x, y) in [(40, 512), (90, 90), (933, 90), (90, 933), (933, 933)] {
                assert_eq!(color(&icon, x, y), [0; 4], "{x} {y}");
            }
        }
    }

    #[test]
    fn anything_else_goes_on_a_light_tile() {
        let drawing = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><circle cx="32" cy="16" r="12" fill="#c81e1e"/></svg>"##;
        for data in [png(64, 32, 4), drawing.to_vec()] {
            let icon = icon(&data);
            assert_eq!(color(&icon, 512, 512), [200, 30, 30, 255]);
            let (top, bottom) = (color(&icon, 512, 86), color(&icon, 512, 938));
            assert!(top[0] > 253 && (224..=226).contains(&bottom[0]) && top[3] == 255, "{top:?} {bottom:?}");
            assert_eq!(color(&icon, 90, 90), [0; 4]);
        }
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert_eq!(make(b"hello").unwrap_err().to_string(), "I couldn't use that picture as an icon.");
    }
}
