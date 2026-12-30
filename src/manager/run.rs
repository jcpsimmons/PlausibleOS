//! PMDLGS.C RunDlgProc and PMCOMMAN.C ExecProgram. The first word names
//! the program and the remaining parameters belong to that program. On
//! macOS a double-quoted word can contain spaces. A single document is
//! delivered directly to the selected native app's load method. Nothing
//! enters a shell, and the process working directory remains unchanged.
use super::*;
use std::path::Path;

fn word(input: &str) -> Option<(&str, &str)> {
    let input = input.trim_start();
    let (token, tail) = if let Some(quoted) = input.strip_prefix('"') {
        let (token, tail) = quoted.split_once('"')?;
        if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
            return None;
        }
        (token, tail)
    } else {
        let (token, tail) = input.split_at(input.find(char::is_whitespace).unwrap_or(input.len()));
        if token.contains(['"', '|', '&', '<', '>', ';', '`']) {
            return None;
        }
        (token, tail)
    };
    (!token.is_empty() && !token.chars().any(char::is_control))
        .then_some((token, tail.trim_start()))
}

fn parse(input: &str, minimized: bool, home: &Path) -> Option<Action> {
    let text = input.trim();
    // Localized display names like "Character Map" remain valid by
    // themselves, even when the user typed the name without quotation marks.
    if let Some(kind) = resolve(text) {
        return Some(if minimized {
            Action::LaunchMinimized(kind)
        } else {
            Action::Launch(kind)
        });
    }
    let (app, tail) = word(text)?;
    let kind = resolve(app)?;
    if !matches!(
        kind,
        Kind::Notepad
            | Kind::Write
            | Kind::Paint
            | Kind::Calendar
            | Kind::Cardfile
            | Kind::Terminal
            | Kind::Pif
            | Kind::Clipboard
            | Kind::Recorder
            | Kind::Packager
            | Kind::SoundRecorder
            | Kind::MediaPlayer
            | Kind::App(_)
    ) {
        return None;
    }
    let (argument, extra) = word(tail)?;
    if !extra.is_empty() || argument.trim().is_empty() {
        return None;
    }
    // Match the common file dialog's home directory and virtual drives.
    let path = crate::commdlg::resolve_path(argument, home, home);
    Some(if minimized {
        Action::LaunchFileMinimized(kind, path)
    } else {
        Action::LaunchFile(kind, path)
    })
}

pub(super) fn command(text: &str, minimized: bool) -> Option<Action> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/"));
    parse(text, minimized, &home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_document_arguments() {
        let home = Path::new("/Users/test");
        for (input, kind, expected) in [
            (
                r#" NOTEPAD "file name.txt"  "#,
                Kind::Notepad,
                "/Users/test/file name.txt",
            ),
            (
                r#""write.exe"   "~/Documents/samples & notes.wri""#,
                Kind::Write,
                "/Users/test/Documents/samples & notes.wri",
            ),
            (
                r#"PBRUSH "A:\draft image.bmp""#,
                Kind::Paint,
                "/Users/test/Documents/draft image.bmp",
            ),
            (
                r#"nOtEpAd.ExE C:\Users\test\today.txt"#,
                Kind::Notepad,
                "/Users/test/today.txt",
            ),
            (
                r#""Sound Recorder" Z:\audio.wav"#,
                Kind::SoundRecorder,
                "/Users/test/Downloads/audio.wav",
            ),
            (r#"write "/tmp/編集中.wri""#, Kind::Write, "/tmp/編集中.wri"),
            (r#"paint "/tmp/sample.bmp""#, Kind::Paint, "/tmp/sample.bmp"),
        ] {
            assert!(
                matches!(parse(input,false,home),Some(Action::LaunchFile(k,path)) if k==kind && path==Path::new(expected)),
                "{input}"
            );
            assert!(
                matches!(parse(input,true,home),Some(Action::LaunchFileMinimized(k,path)) if k==kind && path==Path::new(expected)),
                "{input}"
            );
        }
    }

    #[test]
    fn malformed_or_extra_parameters_are_rejected() {
        let home = Path::new("/Users/test");
        for text in [
            r#"notepad "foo.txt"#,
            r#""notepad"#,
            r#"NOTEPAD "file"extra"#,
            r#"notepad """#,
            r#"WRITE a.wri b.wri"#,
            r#"calculator file.txt"#,
            "notepad foo;echo",
            "notepad foo && bar",
            "/bin/echo hello",
            "unknown.exe x.txt",
            "./notepad a.txt",
            "notepad |",
            r#"pbrush "/tmp/something.bmp" 2"#,
        ] {
            assert!(parse(text, false, home).is_none(), "{text}")
        }
        assert!(matches!(
            parse("Character Map", false, home),
            Some(Action::Launch(Kind::Charmap))
        ));
    }
}
