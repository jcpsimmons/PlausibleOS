//! Glyphs that the original strikes lack, for hosts without CoreText.
//! `assets/fonts/extended.bin` holds the masks that `unicode.rs` makes on
//! macOS: the later Windows ANSI characters in every face, then the DOS code
//! page in the fixed face. The ignored test below rebuilds it.

use super::{Font, text::MASK_SIZE};

const ANSI: &str = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ“”•–—˜™š›œžŸ";
const DOS: &str = "₧⌐░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αΓπΣσµτΦΘΩδ∞φε∩≡≥≤⌠⌡≈∙√ⁿ■";
const FACES: [Font; 34] = [
    Font::System,
    Font::Normal,
    Font::NormalBold,
    Font::Sans10,
    Font::Fixed,
    Font::Serif,
    Font::Serif10,
    Font::Serif12,
    Font::SymbolRaster,
    Font::Symbol,
    Font::Wingdings,
    Font::Arial,
    Font::ArialBold,
    Font::Arial13,
    Font::Arial13Bold,
    Font::Arial15Bold,
    Font::Arial16Bold,
    Font::Arial19,
    Font::Arial20,
    Font::Arial21,
    Font::Arial27,
    Font::Arial28,
    Font::Courier,
    Font::Courier10,
    Font::Courier12,
    Font::CourierNew,
    Font::CourierNew18,
    Font::CourierNew25,
    Font::Times,
    Font::Times13,
    Font::Times15,
    Font::Times15Italic,
    Font::Times21,
    Font::Times29,
];
static MASKS: &[u8] = include_bytes!("../../assets/fonts/extended.bin");

fn record(face: Font) -> usize {
    1 + face.height() as usize * face.row_bytes()
}

pub(super) fn rasterize(face: Font, cluster: &str) -> Option<[u8; MASK_SIZE]> {
    let ch = cluster.chars().next()?;
    if cluster.len() != ch.len_utf8() {
        return None;
    }
    let size = record(face);
    let start = if let Some(n) = ANSI.chars().position(|c| c == ch) {
        let faces = FACES.iter().take_while(|&&f| f != face);
        faces.map(|&f| record(f)).sum::<usize>() * ANSI.chars().count() + n * size
    } else if face == Font::Fixed {
        let n = DOS.chars().position(|c| c == ch)?;
        MASKS.len() - (DOS.chars().count() - n) * size
    } else {
        return None;
    };
    let mut mask = [0; MASK_SIZE];
    mask[..size].copy_from_slice(MASKS.get(start..start + size)?);
    Some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_record_is_present_and_has_ink() {
        let ansi: usize = FACES.iter().map(|&f| record(f)).sum();
        let size = ansi * ANSI.chars().count() + record(Font::Fixed) * DOS.chars().count();
        assert_eq!(MASKS.len(), size);
        for face in FACES {
            for ch in ANSI.chars() {
                let mask = rasterize(face, &ch.to_string()).unwrap();
                assert!(mask[0] > 0 && mask[1..].iter().any(|&b| b != 0));
            }
        }
        assert!(rasterize(Font::Fixed, "█").is_some());
        assert!(rasterize(Font::System, "日").is_none());
    }

    /// EXTENDED_GLYPHS=assets/fonts/extended.bin cargo test --lib rebuild_extended -- --ignored
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "writes a font asset from this Mac's CoreText"]
    fn rebuild_extended_glyphs() {
        let mut out = vec![];
        let mut add = |face, ch: char| {
            let mask = super::super::unicode::rasterize(face, &ch.to_string()).unwrap();
            out.extend_from_slice(&mask[..record(face)]);
        };
        for face in FACES {
            ANSI.chars().for_each(|ch| add(face, ch));
        }
        DOS.chars().for_each(|ch| add(Font::Fixed, ch));
        std::fs::write(std::env::var_os("EXTENDED_GLYPHS").unwrap(), out).unwrap();
    }
}
