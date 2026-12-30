//! The English DOS and PIFEDIT code page. Keep the OEM conversion independent
//! of macOS input and the Windows ANSI screen fonts.
const OEM: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ";

pub(crate) fn to_oem(c: char) -> Option<u8> {
    if c.is_ascii() {
        Some(c as u8)
    } else {
        OEM.chars().position(|x| x == c).map(|i| 128 + i as u8)
    }
}
pub(crate) fn from_oem(c: u8) -> char {
    if c < 128 {
        c as char
    } else {
        OEM.chars().nth((c - 128) as usize).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cp437_roundtrip() {
        for b in 0..=255 {
            assert_eq!(to_oem(from_oem(b)), Some(b))
        }
        assert_eq!(to_oem('é'), Some(0x82));
        assert_eq!(to_oem('π'), Some(0xe3));
        assert_eq!(to_oem('😀'), None)
    }
}
