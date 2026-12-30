//! VGA geometry from the single-selection FILEOPENORD and FILESAVEORD
//! templates (Helv 8). FILEOPEN.C::DrawItem supplies indentation, masks,
//! current-folder glyphs, and disabled Save As list styling.
use super::*;
use crate::{
    gdi::*,
    notepad::dialogs::{LABEL, button, frame, label},
};
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

const WIDTH: i32 = 472;
const HEIGHT: i32 = 247;
pub(super) const fn controls(c: Control) -> Rect {
    match c {
        Name => Rect::new(15, 50, 160, 20),
        Files => Rect::new(15, 75, 160, 106),
        Folders => Rect::new(197, 75, 163, 114),
        Type => Rect::new(16, 209, 158, 20),
        Drives => Rect::new(198, 209, 161, 22),
        OkButton => Rect::new(369, 34, 88, 23),
        Cancel => Rect::new(369, 63, 88, 23),
        // The optional pshHelp slot gives a visible native-picker escape.
        Native => Rect::new(369, 99, 88, 23),
    }
}

static ICONS: LazyLock<Vec<Color>> = LazyLock::new(|| {
    let im = image::load_from_memory_with_format(
        include_bytes!("FILEBMPS.BMP"),
        image::ImageFormat::Bmp,
    )
    .expect("FILEBMPS")
    .to_rgb8();
    // LoadDirDriveBitmap replaces blue with the current list background.
    let mut pixels = Vec::with_capacity(128 * 16);
    for sprite in 0..8 {
        for y in 0..16 {
            for x in 0..16 {
                let [r, g, b] = im.get_pixel(sprite * 16 + x, y).0;
                let raw = u32::from_be_bytes([0, r, g, b]);
                pixels.push(if raw == 0x0000ff {
                    TRANSPARENT
                } else {
                    vga(raw)
                });
            }
        }
    }
    pixels
});
static ARROW: LazyLock<Vec<Color>> = LazyLock::new(|| {
    image::load_from_memory_with_format(include_bytes!("COMBO.BMP"), image::ImageFormat::Bmp)
        .expect("COMBO")
        .to_rgb8()
        .pixels()
        .map(|p| if p[0] == 0 { BLACK } else { TRANSPARENT })
        .collect()
});

fn icon(c: &mut Canvas, x: i32, y: i32, i: usize) {
    c.blit(x, y, 16, 16, &ICONS[i * 256..(i + 1) * 256]);
}

fn shorten(s: &str, limit: i32, keep_end: bool) -> String {
    if LABEL.width(s) <= limit {
        return s.to_owned();
    }
    let mut budget = limit - LABEL.width("...");
    if keep_end {
        for (i, g) in s.grapheme_indices(true).rev() {
            budget -= LABEL.width(g) - LABEL.overhang();
            if budget < 0 {
                return format!("...{}", &s[i + g.len()..]);
            }
        }
    } else {
        for (i, g) in s.grapheme_indices(true) {
            budget -= LABEL.width(g) - LABEL.overhang();
            if budget < 0 {
                return format!("{}...", &s[..i]);
            }
        }
    }
    s.to_owned()
}

fn arrow(c: &mut Canvas, r: Rect) {
    let b = Rect::new(r.right() - 17, r.y, 17, r.h);
    c.fill(b, BLACK);
    let f = b.inset(1);
    c.fill(f, DARK);
    c.fill(Rect::new(f.x, f.y, f.w - 1, 1), WHITE);
    c.fill(Rect::new(f.x, f.y, 1, f.h - 1), WHITE);
    c.fill(Rect::new(f.x + 1, f.y + 1, f.w - 3, f.h - 3), GRAY);
    c.blit(f.x + 4, f.y + (f.h - 9) / 2, 7, 9, &ARROW);
}

fn alert_rect(w: i32, h: i32) -> Rect {
    Rect::new((w - 388) / 2, (h - 145) / 2, 388, 145)
}
pub(super) fn alert_buttons(w: i32, h: i32, confirm: bool) -> (Rect, Rect) {
    let r = alert_rect(w, h);
    let first = Rect::new(r.x + if confirm { 113 } else { 158 }, r.y + 101, 72, 25);
    (first, first.offset(90, 0))
}

impl FileDialog {
    pub(super) fn rect(&self, w: i32, h: i32) -> Rect {
        let (x, y) = self
            .position
            .unwrap_or((88 + (w - 640) / 2, 79 + (h - 480) / 2));
        Rect::new(
            x.clamp(0, (w - WIDTH).max(0)),
            y.clamp(0, (h - HEIGHT).max(0)),
            WIDTH,
            HEIGHT,
        )
    }
    pub(super) fn bar(&self, control: Control) -> Bar {
        let (pos, max) = if control == Folders {
            (self.first_dir, self.listing.folders.len().saturating_sub(7))
        } else {
            (self.first_file, self.listing.files.len().saturating_sub(8))
        };
        let r = controls(control);
        Bar {
            rect: Rect::new(r.right() - 17, r.y, 17, r.h),
            vertical: true,
            position: pos,
            max,
        }
    }
    pub(super) fn combo_len(&self, which: Control) -> usize {
        if which == Type {
            self.filters.len()
        } else {
            self.drives.len()
        }
    }
    pub(super) fn popup_rect(&self, r: Rect, which: Control, selected: usize) -> (Rect, usize) {
        let base = controls(which).offset(r.x, r.y);
        let total = self.combo_len(which);
        let visible = total.min(9);
        let h = visible as i32 * 16 + 2;
        let y = if base.bottom() + h > self.screen.get().1 {
            base.y - h + 1
        } else {
            base.bottom() - 1
        };
        let first = selected.saturating_sub(visible - 1).min(total - visible);
        (Rect::new(base.x, y, base.w, h), first)
    }
    fn list(&self, c: &mut Canvas, r: Rect, control: Control) {
        let area = controls(control).offset(r.x, r.y);
        c.frame(area, BLACK);
        let mut bar = self.bar(control);
        bar.rect = bar.rect.offset(r.x, r.y);
        if bar.max == 0 {
            bar.draw_disabled(c)
        } else {
            bar.draw(c, None);
        }
        let clip = Rect::new(area.x + 1, area.y + 1, area.w - 18, area.h - 2);
        c.push_clip(clip);
        let (first, count, height) = if control == Files {
            (self.first_file, self.listing.files.len(), 13)
        } else {
            (self.first_dir, self.listing.folders.len(), 16)
        };
        for (nth, i) in (first..count).take((clip.h / height) as usize).enumerate() {
            let row = Rect::new(clip.x, clip.y + height * nth as i32, clip.w, height);
            let chosen = if control == Files {
                self.chosen_file == Some(i)
            } else {
                self.chosen_dir == Some(i)
            };
            let selected = chosen && self.focus == control;
            if selected {
                c.fill(row, NAVY);
            }
            let color = if selected {
                WHITE
            } else if control == Files && self.save {
                GRAY
            } else {
                BLACK
            };
            if control == Files {
                c.text(row.x + 4, row.y, &self.listing.files[i], LABEL, color);
            } else {
                let depth = self.listing.depth;
                let index = if i + 1 < depth {
                    0
                } else if i + 1 == depth {
                    1
                } else {
                    2
                };
                let dx = (i.min(depth).min(13) as i32 + 1) * 4;
                let entry = &self.listing.folders[i];
                let name = entry.file_name().and_then(|s| s.to_str()).unwrap_or("c:\\");
                icon(c, row.x + dx, row.y, index);
                c.text(row.x + dx + 20, row.y + 1, name, LABEL, color);
            }
            if selected {
                c.focus_rect_from(row, clip.x, clip.y);
            }
        }
        c.pop_clip();
    }

    fn combo_row(c: &mut Canvas, row: Rect, which: Control, label: &str, highlighted: bool) {
        c.push_clip(row);
        let fg = if highlighted { WHITE } else { BLACK };
        c.fill(row, if highlighted { NAVY } else { WHITE });
        if which == Drives {
            icon(c, row.x + 4, row.y + (row.h - 16) / 2, 4);
            c.text(row.x + 24, row.y + (row.h - 13) / 2, label, LABEL, fg);
        } else {
            c.text(row.x + 2, row.y + (row.h - 13) / 2, label, LABEL, fg);
        }
        if highlighted {
            c.focus_rect_from(row, row.x, row.y);
        }
        c.pop_clip();
    }

    pub fn draw(&self, c: &mut Canvas) {
        self.screen.set((c.w, c.h));
        let r = self.rect(c.w, c.h);
        let x = r.x;
        let y = r.y;
        frame(
            c,
            r,
            if self.save { "Save As" } else { "Open" },
            self.alert.is_none(),
        );
        label(c, x + 16, y + 34, "File &Name:");
        label(c, x + 198, y + 34, "&Directories:");
        label(
            c,
            x + 16,
            y + 193,
            if self.save {
                "Save File as &Type:"
            } else {
                "List Files of &Type:"
            },
        );
        label(c, x + 198, y + 193, "Dri&ves:");
        self.name.draw(
            c,
            controls(Name).offset(x, y),
            self.focus == Name && self.alert.is_none(),
            self.now,
        );
        let name = self.dir.to_string_lossy();
        c.text(x + 198, y + 53, &shorten(&name, 161, true), LABEL, BLACK);
        self.list(c, r, Files);
        self.list(c, r, Folders);
        for (control, text) in [
            (OkButton, "OK"),
            (Cancel, "Cancel"),
            (Native, self.native_label()),
        ] {
            let rect = controls(control).offset(x, y);
            let default = if matches!(self.focus, Cancel | Native) {
                self.focus == control
            } else {
                control == OkButton
            };
            c.button_with(
                rect,
                text,
                ButtonStyle {
                    pressed: matches!(self.capture,Some(Capture::Button(b)) if b==control),
                    default,
                    focused: self.focus == control,
                    ..ButtonStyle::default()
                },
            );
        }
        for (which, value) in [
            (Type, self.filter_label()),
            (Drives, self.drives[self.drive_index()].0.as_str()),
        ] {
            let base = controls(which).offset(x, y);
            c.frame(base, BLACK);
            let row = Rect::new(
                base.x + if which == Type { 1 } else { 3 },
                base.y + 1,
                base.w - 20,
                base.h - 2,
            );
            Self::combo_row(c, row, which, value, self.focus == which);
            arrow(c, base);
        }
        if let Some((which, index)) = self.popup {
            let (rect, first) = self.popup_rect(r, which, index);
            c.fill(rect, WHITE);
            c.frame(rect, BLACK);
            for i in first..(first + self.combo_len(which).min(9)) {
                Self::combo_row(
                    c,
                    Rect::new(
                        rect.x + 1,
                        rect.y + 1 + (i - first) as i32 * 16,
                        rect.w - 2,
                        16,
                    ),
                    which,
                    if which == Type {
                        &self.filters[i].0
                    } else {
                        &self.drives[i].0
                    },
                    i == index,
                );
            }
        }
        if let Some(a) = &self.alert {
            let bounds = alert_rect(c.w, c.h);
            let (yes, no) = alert_buttons(c.w, c.h, matches!(a, Alert::Overwrite { .. }));
            frame(c, bounds, if self.save { "Save As" } else { "Open" }, true);
            match a {
                Alert::Overwrite {
                    path,
                    yes: selected,
                    ..
                } => {
                    let n = path.file_name().unwrap_or_default().to_string_lossy();
                    c.center(bounds.offset(0, -25), &shorten(&n, 355, true), LABEL, BLACK);
                    c.center(
                        bounds,
                        "This file already exists. Replace it?",
                        LABEL,
                        BLACK,
                    );
                    button(c, yes, "&Yes", *selected, true, *selected);
                    button(c, no, "&No", !*selected, true, !*selected);
                }
                Alert::Warning(text) => {
                    c.center(
                        bounds.offset(0, -10),
                        &shorten(text, 355, false),
                        LABEL,
                        BLACK,
                    );
                    button(c, yes, "OK", true, true, true);
                }
            }
        }
    }
}
