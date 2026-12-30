//! The original toolbar, Janus loading strip and offline SITE directory.
use super::*;
use std::sync::LazyLock;

/// The bytes behind a bundled picture, for the webring validator.
pub(super) fn picture_bytes(url: &Url) -> Option<&'static [u8]> {
    raw(entry(url)?.as_str())
}

const IMAGE_SIDE: u32 = 1024;

/// Decode a downloaded GIF, BMP or PNG. Limits keep a small file from
/// expanding into a huge canvas.
pub(super) fn decode(bytes: &[u8]) -> Option<Canvas> {
    use image::ImageFormat::{Bmp, Gif, Png};
    if !matches!(image::guess_format(bytes), Ok(Gif | Bmp | Png)) {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(IMAGE_SIDE);
    limits.max_image_height = Some(IMAGE_SIDE);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    Some(canvas(reader.decode().ok()?.to_rgba8()))
}

fn bitmap(bytes: &[u8]) -> Canvas {
    canvas(image::load_from_memory(bytes).unwrap().to_rgba8())
}
fn canvas(src: image::RgbaImage) -> Canvas {
    let mut dst = Canvas::new(src.width() as i32, src.height() as i32);
    for (pixel, p) in dst.pixels.iter_mut().zip(src.pixels()) {
        *pixel = if p[3] == 0 {
            TRANSPARENT
        } else {
            u32::from_be_bytes([0, p[0], p[1], p[2]])
        };
    }
    dst
}
pub(super) static TOOLS: LazyLock<Canvas> =
    LazyLock::new(|| bitmap(include_bytes!("../../assets/browser/TOOLS.BMP")));
pub(super) static THROB: LazyLock<Canvas> =
    LazyLock::new(|| bitmap(include_bytes!("../../assets/browser/THROB.BMP")));

fn entry(url: &Url) -> Option<String> {
    if url.origin() != home().origin() || url.query().is_some() {
        return None;
    }
    let file = url.path().strip_prefix('/')?.to_ascii_uppercase();
    Some(match file.as_str() {
        "" | "INDEX.HTML" => "INDEX.HTM".into(),
        _ => file,
    })
}

macro_rules! pages {
    ($($file:literal),*) => {
        pub(super) fn local(url:&Url)->Option<&'static str>{
            match entry(url)?.as_str(){
                $($file=>Some(include_str!(concat!("../../assets/browser/",$file))),)*
                _=>None,
            }
        }
    };
}

macro_rules! pictures {
    ($($file:literal),*) => {
        fn raw(name: &str) -> Option<&'static [u8]> {
            match name {
                $($file=>Some(include_bytes!(concat!("../../assets/browser/",$file))),)*
                _=>None,
            }
        }
        pub(super) fn picture(url:&Url)->Option<Arc<Canvas>>{
            match entry(url)?.as_str(){
                $($file=>{
                    static IMAGE:LazyLock<Arc<Canvas>>=LazyLock::new(||Arc::new(bitmap(include_bytes!(concat!("../../assets/browser/",$file)))));
                    Some(IMAGE.clone())
                },)*
                _=>None,
            }
        }
    };
}
pages!(
    "BASED.HTM",
    "GITHUB.HTM",
    "HOME.HTM",
    "INDEX.HTM",
    "LINKEDIN.HTM",
    "MESHMOG.HTM",
    "NEWS.HTM",
    "PANEMOG.HTM",
    "PATREON.HTM",
    "PDL.HTM",
    "RING.HTM",
    "SHOWREEL.HTM",
    "SKRRT.HTM",
    "X.HTM",
    "YT.HTM"
);
pictures!(
    "BUST.GIF",
    "COUNTER.GIF",
    "I_BASED.GIF",
    "I_GITHUB.GIF",
    "I_HOME.GIF",
    "I_LINKED.GIF",
    "I_MESH.GIF",
    "I_NEWS.GIF",
    "I_PANE.GIF",
    "I_PATRON.GIF",
    "I_PDL.GIF",
    "I_REEL.GIF",
    "I_SKRRT.GIF",
    "I_X.GIF",
    "I_YT.GIF",
    "JANUSNOW.GIF",
    "Q_BASED.GIF",
    "Q_GITHUB.GIF",
    "Q_HOME.GIF",
    "Q_LINKED.GIF",
    "Q_MESHMO.GIF",
    "Q_NEWS.GIF",
    "Q_PANEMO.GIF",
    "Q_PATREO.GIF",
    "Q_PDL.GIF",
    "Q_SHOWRE.GIF",
    "Q_SKRRT.GIF",
    "Q_X.GIF",
    "Q_YT.GIF",
    "SIGN.GIF"
);
