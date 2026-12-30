//! WIN31/CORE/SHELL/WINFILE drawing procedures. Original bitmap indices
//! are the BM_IND_* values in WINFILE.H. Win16 DCs become clipped Canvases.
use super::*;
use crate::assets::Asset;
use crate::control::system_color as sys;

static BITMAP: Asset<Vec<Color>> = Asset::new(|p| {
    let raster =
        image::load_from_memory_with_format(p.bytes("icons/bitmap.bmp"), image::ImageFormat::Bmp)
            .expect("WinFile BITMAP.BMP")
            .into_rgb8();
    assert_eq!(raster.dimensions(), (208, 46));
    raster
        .enumerate_pixels()
        .map(|(_, y, p)| {
            let [r, g, b] = p.0;
            let color = Color::from_be_bytes([0, r, g, b]);
            if (y < 16 && color == 0x0000ff) || ((16..32).contains(&y) && color == 0xff00ff) {
                TRANSPARENT
            } else {
                vga(color)
            }
        })
        .collect()
});

fn bit_blt(c: &mut Canvas, x: i32, y: i32, src: Rect) {
    // WFINIT.C LoadBitmaps remaps the two gray entries to the current
    // system button colors. The two transparent keys show COLOR_WINDOW
    // or COLOR_HIGHLIGHT, already painted under each tile.
    let (face, shadow) = (sys(15), sys(16));
    let mut mapped = [TRANSPARENT; DRIVE_W as usize];
    for row in 0..src.h {
        let start = ((src.y + row) * 208 + src.x) as usize;
        let pixels = &BITMAP[start..start + src.w as usize];
        if (face, shadow) == (GRAY, DARK) {
            c.blit(x, y + row, src.w, 1, pixels);
        } else {
            for (dst, &p) in mapped.iter_mut().zip(pixels) {
                *dst = match p {
                    GRAY => face,
                    DARK => shadow,
                    _ => p,
                };
            }
            c.blit(x, y + row, src.w, 1, &mapped[..pixels.len()]);
        }
    }
}

fn tile(c: &mut Canvas, x: i32, y: i32, index: i32, highlight: bool) {
    bit_blt(
        c,
        x,
        y,
        Rect::new(index * 16, i32::from(highlight) * 16, 16, 16),
    )
}

/// WFUTIL.C AddCommas, extended from DWORD to macOS file sizes.
pub(super) fn add_commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn scroll(c: &mut Canvas, s: Scroll) {
    let r = s.rect;
    if r.is_empty() {
        return;
    }
    let vertical = s.axis.vertical();
    crate::notepad::scrollbar(c, r, vertical, s.pos as usize, s.max as usize);
}

impl Files {
    /// WFDRIVES.C DrivesPaint and DrawDrive. Drive A gets the removable
    /// media tile; C and Z use GetDriveOffset's fixed-drive tile.
    fn drives_paint(&self, c: &mut Canvas, bar: Rect, active: bool) {
        c.fill(bar, sys(15));
        c.push_clip(bar);
        let mut next = bar.x;
        for (i, letter) in DRIVES.iter().enumerate() {
            let r = drive_rect(bar, i);
            let focus = active && self.focus == Focus::Drives && i == self.drive_focus;
            let current = self.list.location.drive == i;
            let color = if current && focus {
                c.fill(r, sys(13));
                sys(14)
            } else {
                if current {
                    c.frame(r.inset(1), sys(13));
                }
                sys(18)
            };
            if focus {
                c.focus_rect(r);
            }
            c.text(
                r.x + DRIVE_W + 6,
                r.y + (r.h - FONT.height()) / 2,
                letter,
                FONT,
                color,
            );
            let tile = if i == 0 { 1 } else { 2 };
            bit_blt(
                c,
                r.x + 4,
                r.y + (r.h - DRIVE_H) / 2,
                Rect::new(tile * DRIVE_W, 2 * ITEM, DRIVE_W, DRIVE_H),
            );
            next = r.right();
            if next + r.w > bar.right() {
                next = bar.x;
            }
        }
        let vol = format!(
            "{}: ",
            DRIVES[self.list.location.drive].to_ascii_uppercase()
        );
        let x = if bar.right() - next < FONT.width(&vol) {
            bar.x + FONT.advance('M')
        } else {
            next + (bar.right() - next - FONT.width(&vol)) / 2
        };
        c.text(
            x,
            bar.bottom() - (drive_rect(bar, 0).h + FONT.height()) / 2,
            &vol,
            FONT,
            sys(18),
        );
        c.pop_clip();
    }

    /// TREECTL.C WM_DRAWITEM, including the half-row branch segments and
    /// distinction between the focused and unfocused selection rectangle.
    fn draw_tree(&self, c: &mut Canvas, l: &Layout, active: bool) {
        let r = l.tree;
        if r.is_empty() {
            return;
        }
        c.push_clip(r);
        let indent = FONT.advance('M');
        let first = l.pos(Axis::TreeY) as usize;
        for (row, n) in (first..self.tree_len())
            .take(l.rows as usize + 1)
            .enumerate()
        {
            let node = self.tree_at(n).unwrap();
            let x = r.x + node.depth * 2 * indent - l.pos(Axis::TreeX);
            let y = r.y + row as i32 * ITEM;
            let rc = Rect::new(x, y, 25 + FONT.width(&node.label), ITEM);
            let selected = self.tree_sel == n;
            let focus = selected && self.focus == Focus::Tree && active;
            if node.depth != 0 {
                let branch = x - indent + 2;
                c.line(
                    branch,
                    y + ITEM / 2,
                    branch + FONT.height() - 1,
                    y + ITEM / 2,
                    sys(8),
                );
                for &guide in &self.list.guides {
                    if guide < node.depth {
                        let gx = r.x + guide * 2 * indent - l.pos(Axis::TreeX) - indent + 2;
                        c.line(gx, y, gx, y + ITEM - 1, sys(8));
                    }
                }
                let more = !node.last;
                c.line(
                    branch,
                    y,
                    branch,
                    y + if more { ITEM - 1 } else { ITEM / 2 },
                    sys(8),
                );
            }
            c.fill(rc, if focus { sys(13) } else { sys(5) });
            let index = if self.pluses && node.expanded {
                match (selected, self.collapsed && n == self.list.current) {
                    (true, true) => 8,
                    (true, false) => 9,
                    (false, true) => 6,
                    (false, false) => 10,
                }
            } else if selected {
                7
            } else {
                5
            };
            tile(c, x + 3, y, index, focus);
            c.text(
                x + 22,
                y + ITEM / 2 - FONT.height() / 2,
                &node.label,
                FONT,
                if focus { sys(14) } else { sys(8) },
            );
            if focus {
                c.focus_rect_from(rc, r.x, r.y);
            } else if selected {
                c.frame(rc, sys(13));
            }
        }
        c.pop_clip();
    }

    /// WFDIR.C FixTabsAndThings sets right-justified tab stops for the
    /// columns after the name. Accommodate sizes wider than eight digits.
    fn tabs(&self) -> [i32; 4] {
        let dx = FONT.advance('M');
        let size = self.list.column_width
            + 1
            + FONT
                .width("99999999")
                .max(FONT.width(&self.list.total_bytes.to_string()))
            + dx;
        let date = size + FONT.width("12/30/99") + dx;
        let time = date + FONT.width("12:59:59PM") + dx;
        let flags = time + FONT.width("RHSA") + dx;
        [size, date, time, flags]
    }

    pub(super) fn details_width(&self) -> i32 {
        self.tabs()[3] + 4
    }

    /// WFDIR.C DrawItemFast for names; CreateLBLine and WFDIRSRC.C
    /// DrawItem / RightTabbedTextOut for file details.
    fn draw_item(&self, c: &mut Canvas, cell: Rect, index: usize, active: bool) {
        let selected = self.selection.contains(&index);
        let focus = self.focus == Focus::Directory && active;
        let highlighted = selected && focus;
        c.push_clip(cell);
        if highlighted {
            c.fill(cell, sys(13));
        }
        let fg = if highlighted { sys(14) } else { sys(8) };
        let item = self.list.item(index);
        let name = item.map_or("", |e| e.label.as_str());
        let icon = match item {
            None => 4,
            Some(e) if e.kind == FileType::Directory => 5,
            Some(e) if e.label.starts_with('.') => 3,
            Some(e)
                if matches!(
                    e.kind,
                    FileType::Text | FileType::Image | FileType::Document
                ) =>
            {
                1
            }
            Some(e)
                if [".exe", ".com", ".pif"]
                    .iter()
                    .any(|ext| e.folded.ends_with(ext)) =>
            {
                0
            }
            _ => 2,
        };
        let x = cell.x + if self.details { 2 } else { 3 };
        tile(c, x, cell.y, icon, highlighted);
        let y = cell.y + ITEM / 2 - FONT.height() / 2;
        c.text(x + 17, y, name, FONT, fg);
        if self.details
            && let Some(item) = item
        {
            let size = if item.kind == FileType::Directory {
                String::new()
            } else {
                item.size.to_string()
            };
            let (date, time) = self.list.date_time(item);
            let mut flags = String::new();
            if item.readonly {
                flags.push('R');
            }
            if name.starts_with('.') {
                flags.push('H');
            }
            for (tab, text) in self.tabs().into_iter().zip([size, date, time, flags]) {
                c.text(cell.x + tab - FONT.width(&text), y, &text, FONT, fg);
            }
        }
        if focus && self.caret == index {
            // WFDIR.C DrawItemFast sets the listbox's text and background
            // colors before XORing the monochrome focus brush. On selection
            // this produces alternating black and yellow border pixels.
            let bg = if highlighted { sys(13) } else { sys(5) };
            let brush = std::array::from_fn(|i| if (i ^ (i >> 3)) & 1 == 0 { fg } else { bg });
            for edge in [
                Rect::new(cell.x, cell.y, cell.w, 1),
                Rect::new(cell.x, cell.bottom() - 1, cell.w, 1),
                Rect::new(cell.x, cell.y, 1, cell.h),
                Rect::new(cell.right() - 1, cell.y, 1, cell.h),
            ] {
                c.pattern_blt(edge, &brush, (cell.x, cell.y), Rop3::PATINVERT);
            }
        }
        if selected && !focus {
            c.frame(Rect::new(cell.x + 1, cell.y, cell.w - 2, cell.h), sys(13));
        }
        c.pop_clip();
    }

    fn draw_directory(&self, c: &mut Canvas, l: &Layout, active: bool) {
        let r = l.files;
        if r.is_empty() {
            return;
        }
        c.push_clip(r);
        let count = self.list.count();
        let start = l.pos(Axis::ListX);
        if self.details {
            let first = l.pos(Axis::ListY) as usize;
            let w = r.w.max(self.details_width());
            for (row, index) in (first..count).take(l.rows as usize + 1).enumerate() {
                self.draw_item(
                    c,
                    Rect::new(r.x - start, r.y + row as i32 * ITEM, w, ITEM),
                    index,
                    active,
                );
            }
        } else {
            for col in 0..=(r.w / l.column) {
                for row in 0..l.rows {
                    let index = ((start + col) * l.rows + row) as usize;
                    if index >= count {
                        break;
                    }
                    self.draw_item(
                        c,
                        Rect::new(r.x + col * l.column, r.y + row * ITEM, l.column, ITEM),
                        index,
                        active,
                    );
                }
            }
        }
        c.pop_clip();
    }

    /// WFDIR.C UpdateStatus, GetDirSelData and GetDirStatus. Never count
    /// the synthetic ".." entry. The selection replaces disk stats on focus.
    pub(super) fn status_text(&self) -> (String, String) {
        let list = &self.list;
        let first = if self.pending.is_some() {
            "Reading directory...".into()
        } else if self.focus == Focus::Directory {
            format!(
                "Selected {} file(s) ({} bytes)",
                self.selected_count,
                add_commas(self.selected_size)
            )
        } else if let Some((free, total)) = list.volume {
            format!(
                "{}: {}KB free,  {}KB total",
                DRIVES[list.location.drive].to_ascii_uppercase(),
                add_commas(free),
                add_commas(total)
            )
        } else {
            String::new()
        };
        let second = if list.truncated {
            format!("First {} entries shown", list.entries.len())
        } else if list.unavailable > 0 {
            format!(
                "{} entries, {} unavailable",
                list.entries.len(),
                list.unavailable
            )
        } else {
            format!(
                "Total {} file(s) ({} bytes)",
                list.entries.len(),
                add_commas(list.total_bytes)
            )
        };
        (first, second)
    }

    /// WINFILE.C FrameWndProc / WM_PAINT. Two recessed three-inch fields.
    fn draw_status(&self, c: &mut Canvas, bar: Rect) {
        if bar.is_empty() {
            return;
        }
        let (left, right) = self.status_text();
        c.fill(bar, sys(15));
        c.line(bar.x, bar.y, bar.right() - 1, bar.y, sys(18));
        let width = (bar.w / 2).min(3 * 96);
        for (i, text) in [left, right].into_iter().enumerate() {
            let x = bar.x + if i == 0 { 8 } else { width + 4 };
            let r = Rect::new(x, bar.y + 3, width - 12, bar.h - 5);
            c.frame(r, sys(16));
            c.line(r.x, r.bottom() - 1, r.right() - 1, r.bottom() - 1, sys(20));
            c.line(r.right() - 1, r.y, r.right() - 1, r.bottom() - 1, sys(20));
            c.push_clip(r.inset(1));
            c.text(r.x + 3, r.y + 1, &text, Font::Sans10, sys(18));
            c.pop_clip();
        }
    }

    pub(super) fn draw_window(&self, c: &mut Canvas, r: Rect, active: bool) {
        let l = Layout::new(self, r);
        c.fill(r, sys(5));
        self.draw_status(c, l.status);
        c.push_clip(l.desktop);
        if self.state == State::Minimized {
            let icon = self.minimized_rect(l.desktop);
            crate::icons::draw(c, icon.x + (icon.w - 32) / 2, icon.y, Kind::Files);
            c.center(
                Rect::new(icon.x, icon.y + 32, icon.w, 16),
                &self.list.location.title(),
                FONT,
                sys(8),
            );
        } else {
            let title = compact_path(&self.list.location.title(), (l.child.w - 75).max(0));
            let body = if self.mdi_maximized() {
                l.desktop
            } else {
                let down = match self.drag {
                    Some(Drag::CaptionButton(hit, true)) => Some(hit),
                    _ => None,
                };
                let child = self.frame(l.child);
                child.draw(c, &title, active, down);
                child.client()
            };
            c.fill(body, sys(5));
            self.drives_paint(c, l.drives, active);
            c.line(
                body.x,
                l.drives.bottom(),
                body.right() - 1,
                l.drives.bottom(),
                BLACK,
            );
            self.draw_tree(c, &l, active);
            self.draw_directory(c, &l, active);
            c.line(
                l.divider.right(),
                l.divider.y,
                l.divider.right(),
                l.divider.bottom() - 1,
                BLACK,
            );
            // WFTREE.C TreeWndProc WM_PAINT, the black pane handle.
            c.fill(
                Rect::new(l.divider.x, body.bottom() - BAR - 1, SPLIT, BAR + 1),
                BLACK,
            );
            for bar in l.bars {
                scroll(c, bar);
            }
            for area in [l.tree, l.files] {
                if !area.is_empty() && (area == l.tree || self.details) {
                    let corner = Rect::new(area.right(), area.bottom(), 17, 17);
                    c.fill(corner, sys(15));
                    c.frame(corner, BLACK);
                }
            }
        }
        c.pop_clip();
    }
}
