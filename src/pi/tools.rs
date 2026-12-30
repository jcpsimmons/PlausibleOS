//! PI.C szTools, DoRead, DoWrite and DoEdit. Only run after approval.
//! Relative names address the selected folder. No DOS process or DLL reload.
use crate::files::{Folder, Staged};
use crate::platform::fs::{self, Metadata};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    ffi::CString,
    io::{ErrorKind, Read, Write},
    path::Path,
};

const CB_OUT: usize = 7_000;
const CB_FILE: usize = 60_000;
const CB_EDIT: usize = 58_000;
const MAX_READ: usize = 1_048_576;

pub(super) fn function(name: &str, desc: &str, fields: Value, required: &[&str]) -> Value {
    json!({"type":"function","function":{"name":name, "description":desc,
        "parameters":{"type":"object","properties":fields,"required":required,"additionalProperties":false}
    }})
}

pub(super) fn definitions() -> Value {
    let path = json!({"type":"string","description":"Relative file path inside the selected folder. No hidden files or links."});
    let text = json!({"type":"string"});
    let line = json!({"type":"integer","minimum":1});
    json!([
        function(
            "read",
            "Read a UTF-8 text file. Offset is the first line, starting at 1. Limit is the line count. Output is capped at 7000 bytes.",
            json!({"path":path,"offset":line,"limit":line}),
            &["path"]
        ),
        function(
            "write",
            "Create or overwrite a UTF-8 text file up to 60000 bytes.",
            json!({"path":path,"content":text}),
            &["path", "content"]
        ),
        function(
            "edit",
            "Replace one exact, unique piece of text in a UTF-8 file up to 58000 bytes.",
            json!({"path":path,"oldText":text,"newText":text}),
            &["path", "oldText", "newText"]
        )
    ])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
    content: Option<String>,
    #[serde(rename = "oldText")]
    old: Option<String>,
    #[serde(rename = "newText")]
    new: Option<String>,
}

enum Action {
    Read(usize, usize),
    Write(String),
    Edit(String, String),
}

pub(super) struct Tool {
    path: String,
    action: Action,
}

/// Windows can also reach a long or dotted name by its 8.3 alias, such as
/// GIT~1 for .git. The approval prompt must show the real name.
fn short_name(part: &str) -> bool {
    part.split('~')
        .skip(1)
        .any(|s| s.starts_with(|c: char| c.is_ascii_digit()))
}

/// The real location must be the approved name below the real workspace.
/// This catches links, junctions and aliases however the host spells them.
fn same_place(root: &Path, name: &Path) -> bool {
    let (Ok(root), Ok(found)) = (fs::canonicalize(root), fs::canonicalize(root.join(name))) else {
        return false;
    };
    let expected = root.join(name);
    let mut pairs = expected.components().zip(found.components());
    expected.components().count() == found.components().count()
        && pairs.all(|(a, b)| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}

pub(super) fn text(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

impl Tool {
    pub(super) fn parse(name: &str, args: &str) -> Result<Self, String> {
        if args.len() > 6 * CB_FILE + 4096 {
            return Err("Tool arguments too large.".into());
        }
        let Args {
            path,
            offset,
            limit,
            content,
            old,
            new,
        } = serde_json::from_str(args).map_err(|_| "Invalid file arguments.")?;
        let path = path.replace('\\', "/");
        // Keep paths unambiguous in the VGA approval prompt.
        if path.len() > 512
            || !path.is_ascii()
            || !text(&path)
            || path.contains([':', '\n', '\t', '\r'])
            || (cfg!(windows) && path.split('/').any(short_name))
            || path
                .split('/')
                .any(|s| s.is_empty() || s.len() > 255 || s.starts_with('.') || s.trim() != s)
        {
            return Err("Use a relative ASCII path without hidden files or parent folders.".into());
        }
        let action = match (name, offset, limit, content, old, new) {
            ("read", start, count, None, None, None) if start != Some(0) && count != Some(0) => {
                Action::Read(start.unwrap_or(1), count.unwrap_or(2000))
            }
            ("write", None, None, Some(s), None, None) if s.len() <= CB_FILE && text(&s) => {
                Action::Write(s)
            }
            ("edit", None, None, None, Some(old), Some(new))
                if !old.is_empty()
                    && old.len() <= 14000
                    && new.len() <= 14000
                    && text(&old)
                    && text(&new) =>
            {
                Action::Edit(old, new)
            }
            _ => return Err("Invalid tool, arguments or text size.".into()),
        };
        Ok(Self { path, action })
    }

    pub(super) fn preview(&self) -> String {
        let path = &self.path;
        match &self.action {
            Action::Read(start, count) => format!(
                "Read {path}\nSend up to {count} lines starting at line {start} to the provider."
            ),
            Action::Write(s) => format!("Create or overwrite {path}\n{} bytes\n{s}", s.len()),
            Action::Edit(old, new) => format!("Edit {path}\nReplace:\n{old}\nWith:\n{new}"),
        }
    }

    pub(super) fn run(&self, root: &Path) -> Result<String, String> {
        let max = match self.action {
            Action::Read(..) => MAX_READ,
            Action::Edit(..) => CB_EDIT,
            Action::Write(..) => CB_FILE,
        };
        let file = TextFile::open(
            root,
            &self.path,
            max,
            matches!(self.action, Action::Write(_)),
        )?;
        let (next, response) = match &self.action {
            Action::Read(start, count) => return Ok(read_lines(&file.data, *start, *count)),
            Action::Write(s) => (s.clone(), format!("Wrote {} bytes", s.len())),
            Action::Edit(old, new) => (replace_once(&file.data, old, new)?, "Edited".to_string()),
        };
        file.save(&next)?;
        Ok(response)
    }
}

/// One text file inside the workspace, checked for links, hidden folders
/// and changes behind Pi's back.
pub(super) struct TextFile {
    folder: Folder,
    name: CString,
    prior: Option<Metadata>,
    pub data: String,
}
impl TextFile {
    /// `path` has passed `Tool::parse` or is one of Pi's own fixed names.
    pub fn open(root: &Path, path: &str, max: usize, create: bool) -> Result<Self, String> {
        if !crate::platform::absolute(root)
            || root.parent().is_none()
            || root
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            return Err("Select a workspace folder.".into());
        }
        let full = root.join(path);
        let parent = full.parent().unwrap();
        let folder = Folder::open(parent)
            .map_err(|_| "Cannot open folder. Check for links or missing folders.")?;
        // The desktop can hide a directory even without a leading dot.
        for dir in parent.ancestors().take_while(|dir| *dir != root) {
            let meta = fs::symlink_metadata(dir).map_err(|_| "Folder unavailable.")?;
            if !meta.is_dir() || hidden(&meta) {
                return Err("Choose a visible folder without links.".into());
            }
        }
        if !same_place(root, Path::new(path).parent().unwrap()) {
            return Err("Choose a visible folder without links.".into());
        }
        let name = CString::new(full.file_name().unwrap().as_encoded_bytes())
            .map_err(|_| "Invalid name.")?;
        let (prior, data) = match fs::symlink_metadata(&full) {
            Err(e) if e.kind() == ErrorKind::NotFound && create => (None, String::new()),
            Err(_) => return Err("File unavailable.".into()),
            Ok(meta) => {
                if !meta.is_file() || hidden(&meta) || !same_place(root, Path::new(path)) {
                    return Err("Choose a regular text file without links.".into());
                }
                if meta.len() > max as u64 {
                    return Err(format!("File exceeds {max} bytes."));
                }
                let mut file = folder.read(&name).map_err(|_| "Cannot open file.")?;
                if fs::links(&file).map_err(|_| "File unavailable.")? != 1 {
                    return Err("Choose a regular text file without links.".into());
                }
                let check = |file: &fs::File| {
                    file.metadata()
                        .and_then(|m| crate::kernel::unchanged(&meta, &m))
                        .map_err(|_| "File changed.")
                };
                check(&file)?;
                let mut s = String::new();
                (&mut file)
                    .take(max as u64 + 1)
                    .read_to_string(&mut s)
                    .map_err(|_| "Cannot read UTF-8 text.")?;
                check(&file)?;
                if s.len() > max || !text(&s) {
                    return Err("Expected a UTF-8 text file.".into());
                }
                (Some(meta), s)
            }
        };
        Ok(Self {
            folder,
            name,
            prior,
            data,
        })
    }

    pub fn save(&self, next: &str) -> Result<(), String> {
        if next.len() > CB_FILE {
            return Err("Result exceeds 60000 bytes.".into());
        }
        if self
            .prior
            .as_ref()
            .is_some_and(|m| m.permissions().readonly())
        {
            return Err("File is read-only.".into());
        }
        let mut staged = Staged::new(&self.folder.fd, &self.name)
            .map_err(|_| "Cannot create temporary file.")?;
        staged
            .file
            .write_all(next.as_bytes())
            .map_err(|_| "Cannot write temporary file.")?;
        self.folder
            .verify()
            .and_then(|()| staged.install(&self.name, self.prior.as_ref()))
            .map_err(|_| "Could not save. Check the file and try again.")?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn hidden(meta: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    meta.st_flags() & libc::UF_HIDDEN != 0
}
#[cfg(windows)]
fn hidden(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 2;
    meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}
#[cfg(not(any(target_os = "macos", windows)))]
fn hidden(_: &Metadata) -> bool {
    false
}

fn read_lines(data: &str, start: usize, count: usize) -> String {
    let mut out = String::new();
    for (i, line) in data
        .split_inclusive('\n')
        .skip(start - 1)
        .take(count)
        .enumerate()
    {
        let line = line.replace("\r\n", "\n");
        if out.len() + line.len() > CB_OUT {
            let note = format!("\n[stopped in line {}]", start + i);
            let end = CB_OUT - note.len();
            if out.len() > end {
                out.truncate(out.floor_char_boundary(end));
            } else {
                out.push_str(&line[..line.floor_char_boundary(end - out.len())]);
            }
            out.push_str(&note);
            break;
        }
        out.push_str(&line);
    }
    if out.is_empty() {
        "(empty)".into()
    } else {
        out
    }
}

fn replace_once(data: &str, old: &str, new: &str) -> Result<String, String> {
    let native = |s: &str| {
        let s = s.replace("\r\n", "\n");
        if data.contains("\r\n") {
            s.replace('\n', "\r\n")
        } else {
            s
        }
    };
    let old = native(old);
    let pos = data.find(&old).ok_or("oldText not found.")?;
    if data.rfind(&old) != Some(pos) {
        return Err("oldText appears more than once. Include more context.".into());
    }
    let mut result = data.to_string();
    result.replace_range(pos..pos + old.len(), &native(new));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{MetadataExt, symlink},
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Workspace(PathBuf);
    impl Workspace {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
                "pi-tools-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tool(name: &str, args: Value) -> Tool {
        Tool::parse(name, &args.to_string()).unwrap()
    }

    #[test]
    fn line_ranges_unique_edit_and_atomic_save() {
        let root = &Workspace::new().0;
        fs::create_dir(root.join("src")).unwrap();
        let path = "src/hello.txt";
        let full = root.join(path);
        let create = tool(
            "write",
            json!({"path":r"src\hello.txt","content":"one\r\ntwo\r\nthree\r\n"}),
        );
        assert!(create.preview().contains(path));
        assert!(!full.exists());
        create.run(root).unwrap();
        let first = fs::File::open(&full).unwrap();
        assert_eq!(
            tool("read", json!({"path":path,"offset":2,"limit":1}))
                .run(root)
                .unwrap(),
            "two\n"
        );
        let edit = tool(
            "edit",
            json!({"path":path,"oldText":"two\nthree","newText":"two\nfour"}),
        );
        assert!(edit.preview().contains("four"));
        assert_eq!(edit.run(root).unwrap(), "Edited");
        assert_ne!(
            first.metadata().unwrap().ino(),
            fs::metadata(&full).unwrap().ino()
        );
        assert!(edit.run(root).is_err());
        assert_eq!(fs::read_to_string(&full).unwrap(), "one\r\ntwo\r\nfour\r\n");
        assert_eq!(fs::read_dir(root.join("src")).unwrap().count(), 1);
        assert!(replace_once("aaaa", "aaa", "x").is_err());
        assert_eq!(read_lines("a\nb", usize::MAX, usize::MAX), "(empty)");
        let out = read_lines(&"世".repeat(4000), 1, 1);
        assert!(out.len() <= CB_OUT && out.ends_with("[stopped in line 1]"));
    }

    #[test]
    fn invalid_arguments_rejected_before_consent() {
        assert_eq!(definitions().as_array().unwrap().len(), 3);
        for path in [
            "",
            "..",
            "../p",
            "../outside",
            "a/../b",
            "a/.env",
            ".git/config",
            "/tmp/p",
            "C:\\WIN",
            "a\nb",
            "a//b",
        ] {
            assert!(Tool::parse("read", &json!({"path":path}).to_string()).is_err());
        }
        for (name, args) in [
            ("dos", json!({"path":"x"})),
            ("reload", json!({"path":"x"})),
            ("read", json!({"path":"x","offset":0})),
            ("write", json!({"path":"x","content":"a".repeat(CB_FILE+1)})),
            ("edit", json!({"path":"x","oldText":"","newText":"new"})),
        ] {
            assert!(Tool::parse(name, &args.to_string()).is_err());
        }
    }

    #[test]
    fn aliases_and_nested_links_are_not_the_approved_place() {
        for name in ["GIT~1", "LONGNA~2.TXT", "a~b~3"] {
            assert!(short_name(name));
        }
        for name in ["git", "backup~", "a~b", "note1.txt"] {
            assert!(!short_name(name));
        }
        let outside = &Workspace::new().0;
        let root = &Workspace::new().0;
        fs::create_dir_all(outside.join("sub")).unwrap();
        fs::write(outside.join("sub/file.txt"), "private").unwrap();
        fs::create_dir(root.join("real")).unwrap();
        fs::write(root.join("real/file.txt"), "shared").unwrap();
        symlink(outside, root.join("link")).unwrap();
        symlink(root.join("real"), root.join("alias")).unwrap();
        assert!(same_place(root, Path::new("real/file.txt")));
        assert!(same_place(root, Path::new("")));
        for path in [
            "link/sub",
            "link/sub/file.txt",
            "alias",
            "alias/file.txt",
            "gone",
        ] {
            assert!(!same_place(root, Path::new(path)), "{path}");
        }
        let read = tool("read", json!({"path":"link/sub/file.txt"}));
        assert!(read.run(root).is_err());
        assert!(
            tool("read", json!({"path":"real/file.txt"}))
                .run(root)
                .is_ok()
        );
    }

    #[test]
    fn blocks_links_binary_and_special_files() {
        let outside = &Workspace::new().0;
        let root = &Workspace::new().0;
        fs::write(outside.join("secret"), "untouched").unwrap();
        symlink(outside, root.join("folder")).unwrap();
        symlink(outside.join("secret"), root.join("link")).unwrap();
        fs::hard_link(outside.join("secret"), root.join("hardlink")).unwrap();
        fs::write(root.join("binary"), b"ab\x00cd").unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(root.join("socket")).unwrap();
        for path in ["folder/secret", "link", "hardlink", "binary", "socket"] {
            assert!(tool("read", json!({"path":path})).run(root).is_err());
            assert!(
                tool("write", json!({"path":path,"content":"overwrite"}))
                    .run(root)
                    .is_err()
            );
        }
        assert!(
            tool("write", json!({"path":"folder/new","content":"no"}))
                .run(root)
                .is_err()
        );
        assert!(!outside.join("new").exists());
        assert_eq!(
            fs::read_to_string(outside.join("secret")).unwrap(),
            "untouched"
        );
    }
}
