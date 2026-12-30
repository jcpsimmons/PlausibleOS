//! The `.pos` package: a ZIP archive holding manifest.json, app.wasm and an
//! optional icon.png. Parsing validates everything, including the module, so
//! a caller holding a Package may write it to disk or run it.
use super::{AppId, abi, runtime};
use crate::{gdi::Color, gdi::TRANSPARENT, icons::Icon};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Write};

/// Largest accepted `.pos` file.
pub const PACKAGE_LIMIT: usize = 8 * 1024 * 1024;
/// Largest accepted app.wasm, after decompression.
pub const MODULE_LIMIT: usize = 4 * 1024 * 1024;
/// Largest accepted manifest.json, after decompression.
pub const MANIFEST_LIMIT: usize = 16 * 1024;
/// Largest accepted icon.png, after decompression.
pub const ICON_LIMIT: usize = 64 * 1024;

const MANIFEST: &str = "manifest.json";
const MODULE: &str = "app.wasm";
const ICON: &str = "icon.png";

/// Something an app must ask for in its manifest before it can import the
/// host functions behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    /// Open and save one document at a time through the desktop's dialogs.
    Files,
    /// Copy and paste text, only in answer to a key, click or menu command.
    Clipboard,
    /// Read the local date and time.
    Clock,
}

impl Capability {
    pub const ALL: [Self; 3] = [Self::Files, Self::Clipboard, Self::Clock];
    pub fn name(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Clipboard => "clipboard",
            Self::Clock => "clock",
        }
    }
}

/// Client-area dimensions in VGA pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSpec {
    pub width: i32,
    pub height: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<i32>,
    #[serde(default = "yes")]
    pub resizable: bool,
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub abi: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub window: WindowSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<Capability>,
    /// File extensions offered in the Open and Save dialogs, without dots.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
}

fn printable(field: &str, text: &str, max: usize) -> Result<(), String> {
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(format!(
            "Manifest: {field} must be at most {max} printable characters."
        ));
    }
    Ok(())
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MANIFEST_LIMIT {
            return Err(format!("{MANIFEST} exceeds {MANIFEST_LIMIT} bytes."));
        }
        // Read the version alone first. A package for a later ABI can carry
        // fields this build has never heard of and deserves a clear answer.
        #[derive(Deserialize)]
        struct Version {
            abi: u32,
        }
        let version: Version =
            serde_json::from_slice(bytes).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if version.abi != abi::VERSION {
            return Err(format!(
                "This package needs app ABI {}. This build supports ABI {}.",
                version.abi,
                abi::VERSION
            ));
        }
        let m: Self = serde_json::from_slice(bytes).map_err(|e| format!("{MANIFEST}: {e}"))?;
        m.check()?;
        Ok(m)
    }

    fn check(&self) -> Result<(), String> {
        if !AppId::valid(&self.id) {
            return Err("Manifest: id must look like com.example.app, in lowercase.".into());
        }
        if self.name.trim().is_empty() || self.name.trim() != self.name {
            return Err("Manifest: name is empty or padded with spaces.".into());
        }
        printable("name", &self.name, 40)?;
        if crate::manager::reserved_name(&self.name) {
            return Err(format!(
                "Manifest: the name {} belongs to PlausibleOS.",
                self.name
            ));
        }
        printable("author", &self.author, 80)?;
        printable("description", &self.description, 280)?;
        if self.version_numbers().is_none() {
            return Err("Manifest: version must be three numbers, such as 1.0.0.".into());
        }
        let w = self.window;
        let (mw, mh) = self.min_size();
        if !(64..=1024).contains(&w.width)
            || !(32..=768).contains(&w.height)
            || !(1..=w.width).contains(&mw)
            || !(1..=w.height).contains(&mh)
        {
            return Err(
                "Manifest: window must be 64 to 1024 by 32 to 768, no smaller than its minimum."
                    .into(),
            );
        }
        for (i, c) in self.capabilities.iter().enumerate() {
            if self.capabilities[..i].contains(c) {
                return Err(format!(
                    "Manifest: capability {} is listed twice.",
                    c.name()
                ));
            }
        }
        if self.extensions.len() > 8
            || self.extensions.iter().any(|e| {
                !(1..=8).contains(&e.len())
                    || !e
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        {
            return Err(
                "Manifest: list at most 8 extensions of 1 to 8 lowercase letters or digits.".into(),
            );
        }
        if !self.extensions.is_empty() && !self.has(Capability::Files) {
            return Err("Manifest: extensions need the files capability.".into());
        }
        Ok(())
    }

    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// The version as comparable numbers, for update checks.
    pub fn version_numbers(&self) -> Option<[u32; 3]> {
        let mut parts = self.version.split('.').map(|p| {
            (!p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
                .then(|| p.parse().ok())
                .flatten()
        });
        let v = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(v)
    }

    pub fn min_size(&self) -> (i32, i32) {
        let w = self.window;
        if w.resizable {
            (
                w.min_width.unwrap_or(w.width.min(120)),
                w.min_height.unwrap_or(w.height.min(60)),
            )
        } else {
            (w.width, w.height)
        }
    }
}

/// A fully validated app.
#[derive(Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub(super) wasm: Vec<u8>,
    pub(super) icon: Option<Box<Icon>>,
    icon_png: Option<Vec<u8>>,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Package({} {})", self.manifest.id, self.manifest.version)
    }
}

pub(crate) fn icon(png: &[u8]) -> Result<Box<Icon>, String> {
    if png.len() > ICON_LIMIT {
        return Err(format!("{ICON} exceeds {ICON_LIMIT} bytes."));
    }
    let reader = || image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    // Check the header before decoding so the size bounds the allocation.
    let size = reader()
        .into_dimensions()
        .map_err(|e| format!("{ICON}: {e}"))?;
    if size != (32, 32) {
        return Err(format!("{ICON} must be 32 by 32 pixels."));
    }
    let image = reader()
        .decode()
        .map_err(|e| format!("{ICON}: {e}"))?
        .into_rgba8();
    let mut out = Box::new([TRANSPARENT; 32 * 32]);
    for (d, p) in out.iter_mut().zip(image.pixels()) {
        let [r, g, b, a] = p.0;
        if a >= 128 {
            *d = Color::from_be_bytes([0, r, g, b]);
        }
    }
    Ok(out)
}

impl Package {
    /// Build a package from loose files. Validation is identical to `parse`.
    pub fn from_parts(manifest: &[u8], wasm: &[u8], png: Option<&[u8]>) -> Result<Self, String> {
        let manifest = Manifest::parse(manifest)?;
        if wasm.len() > MODULE_LIMIT {
            return Err(format!("{MODULE} exceeds {MODULE_LIMIT} bytes."));
        }
        let decoded = png.map(icon).transpose()?;
        runtime::validate(&manifest, wasm)?;
        Ok(Self {
            manifest,
            wasm: wasm.into(),
            icon: decoded,
            icon_png: png.map(Into::into),
        })
    }

    /// Read a `.pos` archive. Unexpected entries are an error, so a package
    /// never carries content the installer did not look at.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > PACKAGE_LIMIT {
            return Err(format!("The package exceeds {PACKAGE_LIMIT} bytes."));
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| format!("This is not a .pos package. {e}"))?;
        let (mut manifest, mut wasm, mut png) = (None, None, None);
        for i in 0..zip.len() {
            let entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().map_err(|e| e.to_string())?.into_owned();
            let (slot, limit) = match name.as_str() {
                MANIFEST => (&mut manifest, MANIFEST_LIMIT),
                MODULE => (&mut wasm, MODULE_LIMIT),
                ICON => (&mut png, ICON_LIMIT),
                _ => {
                    return Err(format!(
                        "The package contains an unexpected file, {name:?}."
                    ));
                }
            };
            let mut data = Vec::new();
            // The size in the archive is only a claim. Bound the real output.
            entry
                .take(limit as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|e| format!("{name}: {e}"))?;
            if data.len() > limit {
                return Err(format!("{name} exceeds {limit} bytes."));
            }
            if slot.replace(data).is_some() {
                return Err(format!("The package contains {name} twice."));
            }
        }
        let manifest = manifest.ok_or("The package has no manifest.json.")?;
        let wasm = wasm.ok_or("The package has no app.wasm.")?;
        Self::from_parts(&manifest, &wasm, png.as_deref())
    }

    /// Encode as a `.pos` archive. Equal inputs give equal bytes.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        let manifest = serde_json::to_vec_pretty(&self.manifest).map_err(|e| e.to_string())?;
        let files = [
            (MANIFEST, Some(&manifest)),
            (MODULE, Some(&self.wasm)),
            (ICON, self.icon_png.as_ref()),
        ];
        for (name, data) in files {
            if let Some(data) = data {
                out.start_file(name, options).map_err(|e| e.to_string())?;
                out.write_all(data).map_err(|e| e.to_string())?;
            }
        }
        let bytes = out.finish().map_err(|e| e.to_string())?.into_inner();
        if bytes.len() > PACKAGE_LIMIT {
            return Err(format!("The package exceeds {PACKAGE_LIMIT} bytes."));
        }
        Ok(bytes)
    }

    /// The icon.png exactly as packed.
    pub fn icon_png(&self) -> Option<&[u8]> {
        self.icon_png.as_deref()
    }

    pub fn id(&self) -> AppId {
        AppId::new(&self.manifest.id).expect("validated manifest id")
    }
}
