//! CPOTHER.C GridInit / GridOK and USER's desktop wallpaper bitmap.
//! APPS/WALLPAPE supplies the installer's Windows-directory BMP files.
//! Browse loads a chosen Mac BMP through KERNEL. Janus is the optional
//! PlausibleOS wallpaper, placed after all Win16 and imported choices.
use crate::{gdi::*, kernel::read_file};
use image::{DynamicImage, ImageDecoder, codecs::bmp::BmpDecoder};
use std::{io::Cursor, path::Path, rc::Rc};

fn list() -> &'static [(&'static str, &'static [u8])] {
    crate::assets::current().wallpapers()
}

#[derive(Clone, Default)]
pub(in crate::control) struct Wallpaper {
    pub index: usize,
    image: Option<Rc<Canvas>>,
    imported: Option<(String, Rc<Canvas>)>,
}

/// Validate a bitmap from an asset folder with the code that will draw it.
pub(crate) fn check(bytes: &[u8]) -> Result<(), String> {
    Wallpaper::decode(bytes, true).map(|_| ())
}

impl Wallpaper {
    // No user path, display name or file bytes enter the settings file.
    // Imported wallpaper is a one-session choice. Resolve only compiled
    // resources by name, never a filesystem entry from a saved profile.
    pub fn installed_name(&self) -> &str {
        if self.index <= list().len() || self.index == self.janus_index() {
            self.name(self.index)
        } else {
            "(None)"
        }
    }
    /// The 8.3 name of a bitmap this build may not have.
    pub fn plausible(name: &str) -> bool {
        name.strip_suffix(".BMP").is_some_and(|stem| {
            (1..=8).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    }
    pub fn installed(name: &str) -> Option<Self> {
        let mut wall = Self::default();
        let i = (0..wall.count()).find(|&i| i != wall.browse_index() && wall.name(i) == name)?;
        wall.select(i).ok()?;
        Some(wall)
    }

    pub fn count(&self) -> usize {
        list().len() + 3 + usize::from(self.imported.is_some())
    }
    pub fn janus_index(&self) -> usize {
        self.count() - 1
    }
    pub fn browse_index(&self) -> usize {
        self.count() - 2
    }
    pub fn name(&self, i: usize) -> &str {
        if i == 0 {
            "(None)"
        } else if let Some(&(name, _)) = list().get(i - 1) {
            name
        } else if i == list().len() + 1
            && let Some((ref name, _)) = self.imported
        {
            name
        } else if i == self.janus_index() {
            "Janus"
        } else {
            "Browse..."
        }
    }

    /// A half-size copy keeps the entire 418x560 mark within a VGA desktop.
    /// Resample before realizing the four VGA shades so the one-bit stipple
    /// in the original survives the reduction.
    fn janus() -> Result<Rc<Canvas>, String> {
        let src = image::load_from_memory(include_bytes!("../../../assets/brand/Janus.png"))
            .map_err(|e| e.to_string())?;
        let (w, h) = (src.width() / 2, src.height() / 2);
        let gray = src
            .resize_exact(w, h, image::imageops::FilterType::Lanczos3)
            .into_luma8();
        let mut c = Canvas::new(w as i32, h as i32);
        for (dst, px) in c.pixels.iter_mut().zip(gray.pixels()) {
            *dst = nearest_color(u32::from(px[0]) * 0x010101);
        }
        Ok(Rc::new(c))
    }

    fn decode(bytes: &[u8], installed: bool) -> Result<Rc<Canvas>, String> {
        let decoder = BmpDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let (w, h) = decoder.dimensions();
        if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 12 * 1024 * 1024 {
            return Err("This bitmap is too large for the desktop.".into());
        }
        let rgb = DynamicImage::from_decoder(decoder)
            .map_err(|e| e.to_string())?
            .into_rgb8();
        let mut c = Canvas::new(w as i32, h as i32);
        for (dst, src) in c.pixels.iter_mut().zip(rgb.pixels()) {
            let color = u32::from_be_bytes([0, src[0], src[1], src[2]]);
            *dst = if installed {
                nearest_color(color)
            } else {
                color
            };
        }
        Ok(Rc::new(c))
    }

    pub fn import(&mut self, path: &Path) -> Result<(), String> {
        let image = Self::decode(&read_file(path, 64 * 1024 * 1024)?, false)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.imported = Some((name, image.clone()));
        self.image = Some(image);
        self.index = list().len() + 1;
        Ok(())
    }

    /// True requests the host's file picker. Keep the previous preview
    /// if the picker is cancelled or the new bitmap fails validation.
    pub fn select(&mut self, i: usize) -> Result<bool, String> {
        if self.index == i {
            return Ok(false);
        }
        let image = if i == 0 {
            None
        } else if i == self.janus_index() {
            Some(Self::janus()?)
        } else if let Some((_, bytes)) = list().get(i - 1) {
            Some(Self::decode(bytes, true)?)
        } else if i == list().len() + 1
            && let Some((_, image)) = &self.imported
        {
            Some(image.clone())
        } else {
            return Ok(true);
        };
        self.index = i;
        self.image = image;
        Ok(false)
    }

    pub fn draw(&self, c: &mut Canvas, tile: bool) {
        let Some(bitmap) = &self.image else { return };
        if tile {
            if c.w == 0 {
                return;
            }
            let w = bitmap.w as usize;
            for (y, row) in c.pixels.chunks_exact_mut(c.w as usize).enumerate() {
                let x = (y % bitmap.h as usize) * w;
                for chunk in row.chunks_mut(w) {
                    chunk.copy_from_slice(&bitmap.pixels[x..x + chunk.len()]);
                }
            }
        } else {
            if self.index == self.janus_index() {
                c.clear(BLACK);
            }
            c.blit(
                (c.w - bitmap.w) / 2,
                (c.h - bitmap.h) / 2,
                bitmap.w,
                bitmap.h,
                &bitmap.pixels,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_bitmaps_decode_and_tile_at_desktop_origin() {
        let mut wallpaper = Wallpaper::default();
        assert_eq!(wallpaper.count(), 33);
        let mut c = Canvas::new(645, 481);
        for i in 1..=list().len() {
            assert!(!wallpaper.select(i).unwrap());
            wallpaper.draw(&mut c, true);
            let source = wallpaper.image.as_ref().unwrap();
            let last = (480 % source.h * source.w + 644 % source.w) as usize;
            assert_eq!(c.get_pixel(644, 480), Some(source.pixels[last]));
        }
        c.clear(WHITE);
        wallpaper.draw(&mut c, false);
        assert_eq!(c.get_pixel(0, 0), Some(WHITE));
        assert!(wallpaper.select(31).unwrap());
        assert_eq!(wallpaper.index, 30);
    }
}
