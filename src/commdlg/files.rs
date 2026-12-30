//! Filesystem side of SDK/COMMDLG/FILEDLG.C. Native paths are never
//! lowercased or converted to a DOS 8.3 name. Directory changes are local
//! to this picker, so two windows can't alter each other's working directory.
use crate::platform::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Listing {
    pub files: Vec<String>,
    pub folders: Vec<PathBuf>,
    pub depth: usize,
}

// MatchFile with the original DOS *.* convention and support for long
// filenames, multiple periods, and non-ASCII characters in place of DBCS.
fn match_one(name: &str, spec: &str) -> bool {
    if matches!(spec, "*" | "*.*") {
        return true;
    }
    if let Some(extension) = spec.strip_prefix("*.")
        && !extension.contains(['*', '?'])
    {
        return name
            .strip_suffix(extension)
            .is_some_and(|prefix| prefix.ends_with('.'));
    }
    if !spec.contains(['*', '?']) {
        return spec == name;
    }
    let name: Vec<_> = name.chars().collect();
    let pattern: Vec<_> = spec.chars().collect();
    let (mut n, mut p) = (0, 0);
    let mut wildcard = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                p += 1;
                wildcard = Some((p, n));
            }
            Some(ch) if *ch == '?' || *ch == name[n] => {
                n += 1;
                p += 1;
            }
            _ => {
                let Some((resume, index)) = wildcard else {
                    return false;
                };
                p = resume;
                n = index + 1;
                wildcard = Some((p, n));
            }
        }
    }
    pattern[p..].iter().all(|ch| *ch == '*')
}

// UpdateListBoxes gathers files and directories in one pass. Skip links,
// special devices, and non-UTF-8 names which cannot round trip through
// the editable text box. The native picker is available for other names.
pub(super) fn list(dir: &Path, spec: &str, hidden: bool) -> Result<Listing, String> {
    // FillOutPath: root, all ancestors, current directory, then children.
    let mut out = Listing {
        folders: dir.ancestors().map(Path::to_path_buf).collect(),
        ..Default::default()
    };
    out.folders.reverse();
    out.depth = out.folders.len();
    let patterns = spec.to_lowercase();
    let filters: Vec<_> = patterns
        .split(';')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .take(36)
        .collect();
    let entries = fs::read_dir(dir).map_err(|e| format!("Cannot open this directory. {e}"))?;
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            out.folders.push(entry.path());
        } else if kind.is_file() {
            let lower = name.to_lowercase();
            if filters.is_empty() || filters.iter().any(|p| match_one(&lower, p)) {
                out.files.push(name);
            }
        }
    }
    out.files.sort_by_cached_key(|a| a.to_lowercase());
    out.folders[out.depth..].sort_by_cached_key(|a| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    Ok(out)
}

pub(crate) fn resolve(text: &str, dir: &Path, home: &Path) -> PathBuf {
    if text == "~" {
        return home.to_owned();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home.join(rest);
    }
    // The same aliases displayed by the Drives list and File Manager.
    // Backslashes in ordinary Mac names remain literal.
    if let Some((drive, rest)) = text.split_once(':')
        && (rest.is_empty() || rest.starts_with(['/', '\\']))
    {
        let base = match drive {
            "a" | "A" => home.join("Documents"),
            "z" | "Z" => home.join("Downloads"),
            "c" | "C" => PathBuf::from("/"),
            _ => return dir.join(text),
        };
        return base.join(rest.replace('\\', "/").trim_start_matches('/'));
    }
    dir.join(text)
}

pub(super) fn directory(path: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Directory not found. {e}"))?;
    if !meta.is_dir() {
        return Err("Select a directory, not a file or link.".into());
    }
    fs::canonicalize(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dos_filter_extensions_and_unicode() {
        for (name, mask, expected) in [
            ("autoexec", "*.*", true),
            ("a.b.c", "*.c", true),
            ("a", "*.a", false),
            ("résumé.txt", "r?sum?.txt", true),
            ("notepad.txt", "n*t*d.*", true),
            ("test.c", "t????.c", false),
            ("test.c", "te*nope.c", false),
            ("apparatus.bin", "a*ra*.bin", true),
        ] {
            assert_eq!(match_one(name, mask), expected, "{name} {mask}");
        }
    }
    #[test]
    fn typed_dos_paths_match_drive_aliases() {
        let dir = Path::new("/here");
        let home = Path::new("/home");
        for (input, expected) in [
            (r"C:\Users\test\Résumé.txt", "/Users/test/Résumé.txt"),
            ("c:", "/"),
            (r"A:\2026\Report.txt", "/home/Documents/2026/Report.txt"),
            (r"z:\\memo", "/home/Downloads/memo"),
            ("Z:/saved", "/home/Downloads/saved"),
            ("~/Desktop", "/home/Desktop"),
            (r"notes\today", "/here/notes\\today"),
            ("Résumé: 2026", "/here/Résumé: 2026"),
        ] {
            assert_eq!(resolve(input, dir, home), Path::new(expected), "{input}");
        }
    }
}
