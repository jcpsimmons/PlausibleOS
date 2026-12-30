//! The registry: `catalog/index.json` and the packages beside it. The desktop
//! reads the index leniently and trusts none of it. `validate` is strict and
//! runs in `cargo test`, which makes a submission safe to review.
use crate::apps::{AppId, Capability, PACKAGE_LIMIT, Package};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Where the published registry lives.
pub const BASE_URL: &str =
    "https://raw.githubusercontent.com/jcpsimmons/PlausibleOS/master/catalog/";
/// The live index. Every package URL in it sits beside it.
pub const INDEX_URL: &str =
    "https://raw.githubusercontent.com/jcpsimmons/PlausibleOS/master/catalog/index.json";
pub const INDEX_LIMIT: usize = 512 * 1024;
const FORMAT: u32 = 1;
const ENTRY_LIMIT: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub capabilities: Vec<Capability>,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// The package's icon.png in base64, or empty when it has none.
    pub icon: String,
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Three numbers, compared left to right.
pub fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|p| {
        (!p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    });
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

fn line(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.trim() == text
        && text.chars().count() <= max
        && !text.chars().any(char::is_control)
}

impl Entry {
    /// The index entry for a finished package. Submissions paste this.
    pub fn describe(bytes: &[u8]) -> Result<Self, String> {
        let package = Package::parse(bytes)?;
        let m = &package.manifest;
        Ok(Self {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            capabilities: m.capabilities.clone(),
            url: format!("{BASE_URL}packages/{}", file_name(&m.id, &m.version)),
            size: bytes.len() as u64,
            sha256: sha256(bytes),
            icon: package
                .icon_png()
                .map(|png| STANDARD.encode(png))
                .unwrap_or_default(),
        })
    }

    /// What the desktop requires before it will show an entry.
    fn usable(&self) -> bool {
        AppId::valid(&self.id)
            && line(&self.name, 40)
            && line(&self.author, 80)
            && line(&self.description, 280)
            && version(&self.version).is_some()
            && self.url.starts_with("https://")
            && self.url.len() <= 500
            && !self.url.chars().any(|c| c.is_control() || c == ' ')
            && (1..=PACKAGE_LIMIT as u64).contains(&self.size)
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    pub(super) fn icon_pixels(&self) -> Option<Box<crate::icons::Icon>> {
        if self.icon.is_empty() || self.icon.len() > 2 * crate::apps::ICON_LIMIT {
            return None;
        }
        crate::apps::decode_icon(&STANDARD.decode(&self.icon).ok()?).ok()
    }

    /// The last gate before the installer: the bytes are the ones listed, and
    /// the package asks for exactly what the person was shown. The returned
    /// package is the one to install.
    pub fn check(&self, bytes: &[u8]) -> Result<Package, String> {
        if bytes.len() as u64 != self.size {
            return Err(format!(
                "The download is {} bytes. The catalog lists {}.",
                bytes.len(),
                self.size
            ));
        }
        if sha256(bytes) != self.sha256 {
            return Err("The download does not match the catalog's SHA-256.".into());
        }
        let package = Package::parse(bytes)?;
        let m = &package.manifest;
        let asks = |c: &[Capability]| Capability::ALL.map(|a| c.contains(&a));
        if m.id != self.id
            || m.name != self.name
            || m.version != self.version
            || m.author != self.author
            || m.description != self.description
            || asks(&m.capabilities) != asks(&self.capabilities)
        {
            return Err("The package does not match its catalog entry.".into());
        }
        Ok(package)
    }
}

pub fn file_name(id: &str, version: &str) -> String {
    format!("{id}-{version}.pos")
}

#[derive(Deserialize)]
struct Index {
    format: u32,
    apps: Vec<serde_json::Value>,
    /// Who holds each id. A pin stays after its app is removed, so nobody
    /// else can publish under it. The desktop does not read this.
    #[serde(default)]
    publishers: BTreeMap<String, String>,
}

fn read(bytes: &[u8]) -> Result<Index, String> {
    if bytes.len() > INDEX_LIMIT {
        return Err("The catalog index is too large.".into());
    }
    let index: Index =
        serde_json::from_slice(bytes).map_err(|_| "The catalog index is not readable.")?;
    if index.format != FORMAT {
        return Err("This catalog needs a newer PlausibleOS.".into());
    }
    Ok(index)
}

/// The entries this build can show. A bad or unfamiliar one is skipped, so a
/// later capability does not blank the whole catalog.
pub fn parse(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut seen = BTreeSet::new();
    Ok(read(bytes)?
        .apps
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Entry>(v).ok())
        .filter(|e| e.usable() && seen.insert(e.id.clone()))
        .take(ENTRY_LIMIT)
        .collect())
}

/// Check a registry folder. Every problem is reported, not only the first.
pub fn validate(folder: &Path) -> Result<usize, Vec<String>> {
    let mut problems = Vec::new();
    let index = std::fs::read(folder.join("index.json"))
        .map_err(|e| e.to_string())
        .and_then(|b| read(&b))
        .map_err(|e| vec![format!("index.json: {e}")])?;
    if index.apps.len() > ENTRY_LIMIT {
        problems.push(format!("index.json: more than {ENTRY_LIMIT} apps."));
    }
    let (mut ids, mut names, mut files) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
    for (n, value) in index.apps.iter().enumerate() {
        let entry: Entry = match serde_json::from_value(value.clone()) {
            Ok(e) => e,
            Err(e) => {
                problems.push(format!("entry {}: {e}", n + 1));
                continue;
            }
        };
        let id = &entry.id;
        let mut fail = |why: &str| problems.push(format!("{id}: {why}"));
        if value.as_object().is_some_and(|o| o.len() != 10) {
            fail("the entry has unknown fields.");
        }
        if !entry.usable() {
            fail("a field is empty, too long or malformed.");
            continue;
        }
        ids.push(id.clone());
        match index.publishers.get(id) {
            Some(holder) if *holder == entry.author => {}
            Some(holder) => fail(&format!("this id belongs to {holder}.")),
            None => fail("add the id and its author to publishers."),
        }
        if !names.insert(entry.name.to_lowercase()) {
            fail("another app has this name.");
        }
        let file = file_name(id, &entry.version);
        if entry.url != format!("{BASE_URL}packages/{file}") {
            fail(&format!("url must be {BASE_URL}packages/{file}"));
        }
        let path = folder.join("packages").join(&file);
        files.insert(file);
        if !std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() <= PACKAGE_LIMIT as u64)
        {
            fail("the package is missing, not a regular file or too large.");
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                fail(&e.to_string());
                continue;
            }
        };
        match Entry::describe(&bytes) {
            Err(e) => fail(&format!("the package does not validate. {e}")),
            Ok(real) => {
                for (field, same) in [
                    ("id", real.id == entry.id),
                    ("name", real.name == entry.name),
                    ("version", real.version == entry.version),
                    ("author", real.author == entry.author),
                    ("description", real.description == entry.description),
                    ("capabilities", real.capabilities == entry.capabilities),
                    ("size", real.size == entry.size),
                    ("sha256", real.sha256 == entry.sha256),
                    ("icon", real.icon == entry.icon),
                ] {
                    if !same {
                        fail(&format!("{field} does not match the package."));
                    }
                }
            }
        }
    }
    for (id, holder) in &index.publishers {
        if !AppId::valid(id) || !line(holder, 80) {
            problems.push(format!("publishers: {id:?} is malformed."));
        }
    }
    if !ids.windows(2).all(|w| w[0] < w[1]) {
        problems.push("index.json: list apps once each, sorted by id.".into());
    }
    for found in std::fs::read_dir(folder.join("packages"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = found.file_name().to_string_lossy().into_owned();
        if !files.contains(&name) {
            problems.push(format!("packages/{name}: no entry lists this file."));
        }
    }
    if problems.is_empty() {
        Ok(ids.len())
    } else {
        Err(problems)
    }
}
