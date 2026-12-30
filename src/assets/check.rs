//! Validation for files from a pack folder. The drawing code indexes these
//! resources directly, as the 1992 code did. Reject anything it cannot index.
use crate::{control, gdi::FACES, help, icons, manager, pointer, write};
use image::ImageFormat;

type Check = Result<(), String>;

fn require(ok: bool, message: &str) -> Check {
    ok.then_some(()).ok_or_else(|| message.to_owned())
}

pub(super) fn file(name: &str, bytes: &'static [u8], original: &[u8]) -> Check {
    let (folder, file) = name.split_once('/').unwrap_or(("", name));
    let extension = file.rsplit_once('.').map_or("", |(_, e)| e);
    match (folder, extension) {
        (_, "ico" | "ICO") => require(
            icons::try_decode(bytes).is_some(),
            "not a 32 by 32 Windows icon",
        ),
        ("cursors", _) => require(
            pointer::unpack(bytes).is_some(),
            "not a 32 by 32 monochrome Windows cursor",
        ),
        (_, "bmp" | "BMP" | "DIB") => bitmap(bytes, original),
        ("fonts", "FNT") => fnt(bytes),
        ("fonts", "bin") if file == "oem7x13.bin" => {
            require(bytes.len() == 3328, "not a 256 character 7 by 13 font")
        }
        ("fonts", "bin") => {
            debug_assert!(FACES.contains(&&file[..file.len() - 4]));
            require(
                bytes.len() == original.len(),
                "a glyph file must keep its cell size and 224 characters",
            )
        }
        ("prompt", _) => require(bytes.len() == 3072, "not a 256 character 8 by 12 font"),
        ("write", "bin") => write::check_strikes(bytes),
        ("clock", _) => clock(bytes),
        ("groups", _) => require(manager::valid_group(bytes), "damaged group file"),
        ("help", _) => help::topics::check(bytes),
        ("control", "BIN") => require(bytes.len() == original.len(), "not 48 colors"),
        ("control", "INI") => {
            let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            if file == "SCHEMES.INI" {
                control::check_schemes(text)
            } else {
                Ok(())
            }
        }
        _ => Err("no rule for this file".into()),
    }
}

// Several one-bit bitmaps are read in place, past a header of known length.
// Matching the size and the pixel offset is enough for those. Every bitmap
// must also decode to the dimensions the layout expects.
fn bitmap(bytes: &[u8], original: &[u8]) -> Check {
    let size = |b: &[u8]| {
        image::load_from_memory_with_format(b, ImageFormat::Bmp)
            .map(|i| (i.width(), i.height()))
            .map_err(|e| e.to_string())
    };
    let (got, want) = (size(bytes)?, size(original)?);
    if got != want {
        return Err(format!(
            "expected {} by {} pixels, found {} by {}",
            want.0, want.1, got.0, got.1
        ));
    }
    let depth = |b: &[u8]| (b[10], if b[14] == 12 { b[24] } else { b[28] });
    require(
        depth(bytes) == depth(original)
            && (depth(original).1 != 1 || bytes.len() >= original.len()),
        "expected the same bit depth and header size as the original",
    )
}

// A cut-off TrueType file can still open. Ask for every digit and letter.
fn clock(bytes: &[u8]) -> Check {
    use ab_glyph::Font;
    let font = ab_glyph::FontRef::try_from_slice(bytes).map_err(|e| e.to_string())?;
    require(
        "/0123456789:AMP"
            .chars()
            .all(|c| font.outline(font.glyph_id(c)).is_some()),
        "missing a clock digit",
    )
}

/// Windows 2.x raster font, characters 32 to 255 in 20 rows.
fn fnt(bytes: &[u8]) -> Check {
    let word = |i: usize| {
        bytes
            .get(i..i + 2)
            .map(|b| usize::from(b[0]) | usize::from(b[1]) << 8)
    };
    for code in 0..224 {
        let i = 118 + 4 * code;
        let end = word(i)
            .zip(word(i + 2))
            .map(|(width, start)| start + width.div_ceil(8) * 20);
        require(
            end.is_some_and(|end| end <= bytes.len()),
            "damaged raster font",
        )?;
    }
    Ok(())
}
