//! CLKINIT.C ParseSavedFlags, PrepareSavedFlags, ParseSavedWindow and
//! PrepareSavedWindow. CLOCK.C SaveClockOptions writes the [Clock] section.
//! USER applies the saved placement, iconic and topmost flags within the desktop.
use super::{Clock, font::FACES};
use crate::{
    gdi::Rect,
    kernel::{read_file, write_file},
};
use std::{fmt::Write, path::PathBuf};

const LIMIT: usize = 64 * 1024;

pub(super) struct Profile {
    path: PathBuf,
    loaded: Option<String>,
    initial: String,
}

fn number(s: &str) -> bool {
    s.trim().parse::<i16>().unwrap_or(0) != 0
}

fn parse_window(value: &str) -> Option<Rect> {
    let mut parts = value.split(',');
    let mut word = || parts.next()?.trim().parse::<i16>().ok().map(i32::from);
    let (left, top, right, bottom) = (word()?, word()?, word()?, word()?);
    (left < right && top < bottom).then(|| Rect::new(left, top, right - left, bottom - top))
}

impl Clock {
    /// A native profile is opt-in. Default and headless instances do no I/O.
    pub fn with_settings(path: PathBuf) -> Self {
        let loaded = match crate::platform::fs::exists(&path) {
            Ok(false) => None,
            Ok(true) => match read_file(&path, LIMIT)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            {
                Some(s) if !s.contains('\0') => Some(s),
                _ => return Self::default(),
            },
            Err(_) => return Self::default(),
        };
        let mut clock = Self::default();
        if let Some(text) = &loaded
            && !clock.parse_options(text)
        {
            return Self::default();
        }
        let initial = clock.options();
        clock.profile = Some(Profile {
            path,
            loaded,
            initial,
        });
        clock
    }

    fn parse_options(&mut self, value: &str) -> bool {
        let mut section = false;
        let mut found = false;
        let mut maximized = false;
        let mut placement = None;
        for line in value.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.eq_ignore_ascii_case("[Clock]");
                found |= section;
                continue;
            }
            if !section {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "options" => {
                    let mut words = value.split(',').filter(|v| !v.is_empty()).map(number);
                    let [analog, iconic, no_seconds, no_title, topmost, no_date] =
                        std::array::from_fn(|_| words.next().unwrap_or(false));
                    self.digital = !analog;
                    self.seconds = !no_seconds;
                    self.date = !no_date;
                    self.no_title = no_title;
                    self.iconic = iconic;
                    self.topmost = topmost;
                }
                "position" => placement = parse_window(value),
                "maximized" => maximized = number(value),
                "noshadow" => self.no_shadow = number(value),
                "sfont" => {
                    if let Some(&(font, _)) = FACES
                        .iter()
                        .find(|(_, name)| name.eq_ignore_ascii_case(value))
                    {
                        self.font = font;
                    }
                }
                _ => {}
            }
        }
        self.placement = placement.map(|r| (r, maximized));
        found || value.trim().is_empty()
    }

    fn options(&self) -> String {
        let values = [
            !self.digital,
            self.iconic,
            !self.seconds,
            self.no_title,
            self.topmost,
            !self.date,
        ]
        .map(|flag| if flag { "1" } else { "0" })
        .join(",");
        let name = FACES
            .iter()
            .find(|(f, _)| *f == self.font)
            .map_or("Arial", |v| v.1);
        let mut output = format!("Options={values}\r\nsFont={name}\r\n");
        if let Some((r, maximized)) = self.placement {
            let _ = write!(
                output,
                "Maximized={}\r\nPosition={},{},{},{}\r\n",
                u8::from(maximized),
                r.x,
                r.y,
                r.right(),
                r.bottom()
            );
        }
        output
    }

    fn store(&self) -> Result<(), String> {
        let Some(profile) = &self.profile else {
            return Ok(());
        };
        let options = self.options();
        if profile.initial == options {
            return Ok(());
        }
        let mut output = String::new();
        let mut in_clock = false;
        let mut inserted = false;
        if let Some(data) = &profile.loaded {
            if read_file(&profile.path, LIMIT)? != data.as_bytes() {
                return Err("Clock settings changed in another session.".into());
            }
            // Keep comments, unrelated sections and keys such as NoShadow.
            for line in data.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') {
                    in_clock = trimmed.eq_ignore_ascii_case("[Clock]");
                } else if in_clock
                    && let Some((key, _)) = trimmed.split_once('=')
                    && matches!(
                        key.trim().to_ascii_lowercase().as_str(),
                        "options" | "sfont" | "maximized" | "position"
                    )
                {
                    continue;
                }
                output.push_str(line);
                output.push_str("\r\n");
                if in_clock && !inserted {
                    output.push_str(&options);
                    inserted = true;
                }
            }
        } else if crate::platform::fs::exists(&profile.path).unwrap_or(true) {
            return Err("Clock settings already exist.".into());
        }
        if !inserted {
            output.push_str("[Clock]\r\n");
            output.push_str(&options);
        }
        if output.len() > LIMIT {
            return Err("Clock settings file is too large.".into());
        }
        if let Some(parent) = profile.path.parent() {
            crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_file(&profile.path, output.as_bytes())
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let Err(error) = self.store()
        {
            eprintln!("Could not save Clock settings. {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{App, Event},
        gdi::Font,
    };

    #[test]
    fn six_flags_and_window_use_the_original_order() {
        let mut clock = Clock::default();
        assert!(clock.parse_options("[Clock]\r\nOptions=1,0,1,1,0,0\r\nPosition=11,22,219,248\r\nMaximized=1\r\nsFont=Courier New\r\nNoShadow=1\r\n"));
        assert!(
            !clock.digital && !clock.seconds && clock.date && clock.frameless() && clock.no_shadow
        );
        assert_eq!(clock.placement(), Some((Rect::new(11, 22, 208, 226), true)));
        assert_eq!(clock.font, Font::CourierNew);
        assert!(clock.options().contains("Options=1,0,1,1,0,0\r\n"));
        assert!(clock.parse_options("[clock]\nOptions=1\nPosition=7,9,4,3"));
        assert!(!clock.digital && clock.seconds && clock.date && !clock.frameless());
        assert!(clock.placement().is_none());
    }

    #[test]
    fn settings_round_trip_and_external_edits_are_preserved() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/accessories");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("clock-{}.ini", std::process::id()));
        write_file(&path, b"[Clock]\r\nNoShadow=1\r\n[Other]\r\nKeep=1\r\n").unwrap();
        {
            let mut app = Clock::with_settings(path.clone());
            app.event(Event::Command("analog"), 200, 180);
            app.save_placement(Rect::new(11, 22, 208, 226), false);
        }
        let saved = String::from_utf8(read_file(&path, LIMIT).unwrap()).unwrap();
        assert!(saved.contains("NoShadow=1\r\n[Other]\r\nKeep=1\r\n"));
        let mut other = Clock::with_settings(path.clone());
        assert!(!other.digital && other.no_shadow);
        assert_eq!(
            other.placement(),
            Some((Rect::new(11, 22, 208, 226), false))
        );
        other.event(Event::Command("digital"), 200, 180);
        write_file(&path, b"[Clock]\r\nsFont=Courier\r\n").unwrap();
        assert!(other.store().is_err());
        other.profile = None;
        assert_eq!(
            read_file(&path, LIMIT).unwrap(),
            b"[Clock]\r\nsFont=Courier\r\n"
        );
        std::fs::remove_file(path).unwrap();
    }
}
