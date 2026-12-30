//! WIN31/APPS/PBRUSH/PRINTDLG.C and PRINTIMG.C. The Win16 print DC and
//! segmented bitmap bands are replaced by one reusable Letter canvas. The
//! work bitmap already contains floating picks and uncommitted text. XOR
//! selection outlines, zoom, scroll offsets and carets belong to the display.
use super::*;
use crate::printing::{DPI, MAX_PAGES, PAGE_H, PAGE_W, PrintJob, blank as blank_page};
use time::OffsetDateTime;

const DISPLAY_DPI: i32 = 96;
const PRINTER_FONT: Font = Font::Courier10;
const INVALID_MARGINS: &str = "The margins leave no room for the image.";

/// PRINTDLG.C ValidateMargins compares units of 1/100 inch *before* the
/// device's integer conversion. ComputePrintRect then floors each margin.
pub(super) fn compute_print_rect(settings: &[String; 6]) -> Result<Rect, &'static str> {
    let margin = |i: usize| {
        controls::hundredths(&settings[i])
            .map(i64::from)
            .ok_or("Enter valid margins.")
    };
    let (top, bottom, left, right) = (margin(0)?, margin(1)?, margin(2)?, margin(3)?);
    let dpi = i64::from(DPI);
    if (left + right) * dpi >= i64::from(PAGE_W) * 100
        || (top + bottom) * dpi >= i64::from(PAGE_H) * 100
    {
        return Err(INVALID_MARGINS);
    }
    let pels = |v: i64| (v * dpi / 100) as i32;
    let (x, y) = (pels(left), pels(top));
    Ok(Rect::new(
        x,
        y,
        PAGE_W - x - pels(right),
        PAGE_H - y - pels(bottom),
    ))
}

/// PRINTIMG.C PrintToImage rounds the trailing edge up to the next source
/// pel. The leading edge starts at the current tile's origin.
fn print_to_image(extent: i32) -> i32 {
    (extent * DISPLAY_DPI + DPI - 1) / DPI
}

/// PRINTIMG.C ImageToPrint uses integer division at 100% scaling.
fn image_to_print(extent: i32) -> i32 {
    extent * DPI / DISPLAY_DPI
}

struct PrintLayout {
    body: Rect,
    tile: Pt,
    pages: usize,
}

/// PRINTIMG.C InitPrinting. Compute and check the entire job's sheet count
/// before allocating a printer surface, including when margins are very large.
fn init_printing(image: &Canvas, settings: &[String; 6]) -> Result<PrintLayout, String> {
    if !document::acceptable(image.w, image.h) || image.pixels.len() != (image.w * image.h) as usize
    {
        return Err("The picture does not have valid bitmap dimensions.".into());
    }
    let body = compute_print_rect(settings)?;
    let tile = (
        print_to_image(body.w).min(image.w),
        print_to_image(body.h).min(image.h),
    );
    let pages =
        (image.w as usize).div_ceil(tile.0 as usize) * (image.h as usize).div_ceil(tile.1 as usize);
    if pages > MAX_PAGES {
        return Err(format!(
            "This picture needs {pages} pages. Reduce the margins or image size to print up to {MAX_PAGES} pages."
        ));
    }
    Ok(PrintLayout { body, tile, pages })
}

/// PRINTIMG.C TranslateString and the USA resource IDSLetters. Text begins
/// centered. Directives switch runs between the three buffers. Use bounded
/// Unicode strings in place of the original 80-byte ANSI output arrays.
fn translate_string(
    template: &str,
    filename: &str,
    page: usize,
    now: OffsetDateTime,
) -> [String; 3] {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut result = [String::new(), String::new(), String::new()];
    let mut align = 1;
    let mut chars = template.chars().take(78).peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            result[align].push(ch);
            continue;
        }
        let Some(code) = chars.next() else {
            break;
        };
        let dst = &mut result[align];
        match code.to_ascii_lowercase() {
            'l' => align = 0,
            'c' => align = 1,
            'r' => align = 2,
            '&' => dst.push('&'),
            'f' => dst.extend(filename.chars().take(79)),
            'p' => {
                let mut offset = 0usize;
                if chars.next_if_eq(&'+').is_some() {
                    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                        offset = offset
                            .saturating_mul(10)
                            .saturating_add((digit as usize) - ('0' as usize));
                    }
                }
                dst.push_str(&page.saturating_add(offset).to_string());
            }
            't' => dst.push_str(&format!(
                "{:02}:{:02}:{:02}",
                now.hour(),
                now.minute(),
                now.second()
            )),
            'd' => dst.push_str(&format!(
                "{} {} {:02} {:04}",
                DAYS[now.weekday().number_days_from_sunday() as usize],
                MONTHS[now.month() as usize - 1],
                now.day(),
                now.year()
            )),
            _ => {}
        }
    }
    for buffer in &mut result {
        if let Some((offset, _)) = buffer.char_indices().nth(79) {
            buffer.truncate(offset);
        }
    }
    result
}

/// PRINTIMG.C PrintHeaderFooter. The header uses TA_BOTTOM and the footer
/// TA_TOP, both separated from the printed image by a full line.
fn print_header_footer(
    page: &mut Canvas,
    body: Rect,
    settings: &[String; 6],
    name: &str,
    number: usize,
    now: OffsetDateTime,
) {
    let font = PRINTER_FONT;
    let line = font.height() + font.external_leading();
    for (text, y) in [
        (&settings[4], body.y - line - font.height()),
        (&settings[5], body.bottom() + line),
    ] {
        if text.is_empty() || y + font.height() <= 0 || y >= page.h {
            continue;
        }
        let fields = translate_string(text, name, number, now);
        for (align, s) in fields.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let x = match align {
                0 => body.x,
                1 => (body.x + body.right()) / 2 - font.width(s) / 2,
                _ => body.right() - font.width(s),
            };
            page.text(x, y, s, font, BLACK);
        }
    }
}

/// PRINTIMG.C PrintBand, VBitBlt(hWorkVBM, SRCCOPY). At 96 DPI the
/// non-monochrome path copies a scan line directly. A pending monochrome
/// brush is realized at the bitmap origin, just as it is on commit.
fn print_band(page: &mut Canvas, body: Rect, doc: &Document, source: Rect) {
    let image = &doc.page;
    let width = image_to_print(source.w).min(body.w);
    let height = image_to_print(source.h).min(body.h);
    for row in 0..height {
        let y = source.y + row * source.h / height;
        let start = (y * image.w + source.x) as usize;
        let src = &image.pixels[start..start + source.w as usize];
        let target = ((body.y + row) * page.w + body.x) as usize;
        let dst = &mut page.pixels[target..target + width as usize];
        if !doc.mono && width == source.w {
            dst.copy_from_slice(src);
        } else {
            for (col, pixel) in dst.iter_mut().enumerate() {
                let x = col as i32 * source.w / width;
                let value = src[x as usize];
                *pixel = if doc.mono {
                    mono_pixel(value, source.x + x, y)
                } else {
                    value
                };
            }
        }
    }
}

impl Paint {
    /// PRINTIMG.C ActualPrintImg iterates the print area across the row,
    /// then down to the next row. Each partial edge tile stays at its
    /// natural size. PrintJob consumes the sheet before the next clear.
    pub(super) fn print_image(&self) -> Result<PrintJob, String> {
        let image = &self.doc.page;
        let layout = init_printing(image, &self.page_setup)?;
        let (w, h) = layout.tile;
        let mut job = PrintJob::new(self.title());
        let mut sheet = blank_page();
        let now = crate::platform::now();
        for y in (0..image.h).step_by(h as usize) {
            for x in (0..image.w).step_by(w as usize) {
                if !job.is_empty() {
                    sheet.clear(WHITE);
                }
                let source = Rect::new(x, y, w.min(image.w - x), h.min(image.h - y));
                print_header_footer(
                    &mut sheet,
                    layout.body,
                    &self.page_setup,
                    self.display_name(),
                    job.len() + 1,
                    now,
                );
                print_band(&mut sheet, layout.body, &self.doc, source);
                job.push(&sheet)?;
            }
        }
        debug_assert_eq!(job.len(), layout.pages);
        Ok(job)
    }
}

#[cfg(test)]
mod tests;
