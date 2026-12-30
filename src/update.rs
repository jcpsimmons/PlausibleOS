//! Self-update from GitHub Releases. A release carries the app archive, a small
//! JSON manifest and an ed25519 signature over the manifest bytes. Nothing is
//! installed unless the signature matches the key compiled in here, the
//! version is newer than the running one and the archive matches the size and
//! SHA-256 the manifest names.
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MANIFEST: &str = "PlausibleOS-update.json";
pub const SIGNATURE: &str = "PlausibleOS-update.json.sig";
/// Public half of the release signing key.
pub const PUBLIC_KEY: [u8; 32] = [
    0xdf, 0x48, 0xe5, 0xf4, 0xeb, 0x24, 0x6b, 0xc0, 0xa7, 0x27, 0x6b, 0x98, 0xbe, 0xa7, 0x82, 0xc8,
    0xaf, 0xe5, 0x4d, 0x20, 0x4b, 0x99, 0x73, 0xe2, 0xc7, 0x60, 0xd7, 0x9a, 0xca, 0x4c, 0xfd, 0x77,
];
const APP: &str = "com.deniabilitylabs.PlausibleOS";
const RELEASES: &str = "https://github.com/jcpsimmons/PlausibleOS/releases";
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl Manifest {
    pub fn describe(version: &str, file: &str, data: &[u8]) -> Self {
        Self {
            app: APP.into(),
            version: version.into(),
            file: file.into(),
            size: data.len() as u64,
            sha256: hex(&Sha256::digest(data)),
        }
    }
    pub fn verify_archive(&self, data: &[u8]) -> Result<(), String> {
        if data.len() as u64 != self.size {
            return Err("The download is incomplete.".into());
        }
        if hex(&Sha256::digest(data)) != self.sha256 {
            return Err("The download does not match the signed release.".into());
        }
        Ok(())
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// MAJOR.MINOR.PATCH only. Pre-release tags are never offered.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.');
    let mut out = [0; 3];
    for value in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

pub fn newer(candidate: &str, current: &str) -> bool {
    matches!(
        (parse_version(candidate), parse_version(current)),
        (Some(a), Some(b)) if a > b
    )
}

/// Check the signature before reading anything out of the manifest.
pub fn verify_manifest(
    text: &[u8],
    signature: &[u8],
    public_key: &[u8; 32],
) -> Result<Manifest, String> {
    const BAD: &str = "The update signature is not valid.";
    let signature = std::str::from_utf8(signature)
        .ok()
        .and_then(|s| unhex::<64>(s.trim()))
        .ok_or(BAD)?;
    VerifyingKey::from_bytes(public_key)
        .map_err(|_| BAD)?
        .verify_strict(text, &Signature::from_bytes(&signature))
        .map_err(|_| BAD)?;
    let manifest: Manifest =
        serde_json::from_slice(text).map_err(|_| "The update manifest is unreadable.")?;
    let plain = !manifest.file.starts_with('.')
        && manifest
            .file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if manifest.app != APP
        || parse_version(&manifest.version).is_none()
        || manifest.file.is_empty()
        || !plain
        || manifest.size == 0
        || manifest.size > LIMIT
    {
        return Err("The update manifest is unreadable.".into());
    }
    Ok(manifest)
}

/// Where the desktop learns about releases. Tests supply their own.
pub trait Feed: Send + Sync {
    /// `None` means this build is current.
    fn check(&self) -> Result<Option<Manifest>, String>;
    fn install(&self, update: &Manifest) -> Result<(), String>;
}

pub struct GitHub;

impl Feed for GitHub {
    fn check(&self) -> Result<Option<Manifest>, String> {
        let base = format!("{RELEASES}/latest/download");
        let text = fetch(&format!("{base}/{MANIFEST}"), 4096)?;
        let signature = fetch(&format!("{base}/{SIGNATURE}"), 4096)?;
        let manifest = verify_manifest(&text, &signature, &PUBLIC_KEY)?;
        Ok(newer(&manifest.version, VERSION).then_some(manifest))
    }

    fn install(&self, update: &Manifest) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let app = bundle_of(&exe)?;
        let url = format!("{RELEASES}/download/v{}/{}", update.version, update.file);
        install(update, VERSION, &app, |to| {
            curl(&url, update.size, 900, Some(to)).map(drop)
        })
    }
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    curl(url, limit, 20, None)
}

/// The system HTTP client, HTTPS only, with no personal configuration.
fn curl(url: &str, limit: u64, seconds: u32, to: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut command = Command::new("/usr/bin/curl");
    command
        .env_clear()
        .args(["-q", "--silent", "--fail", "--location", "--globoff"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "10", "--max-redirs", "5"])
        .args(["--max-time", &seconds.to_string()])
        .args(["--max-filesize", &limit.to_string()]);
    if let Some(path) = to {
        command.arg("--output").arg(path);
    }
    let output = command
        .args(["--", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Could not start the system HTTP client.")?;
    if !output.status.success() || output.stdout.len() as u64 > limit {
        return Err("GitHub did not return a release. Try again later.".into());
    }
    Ok(output.stdout)
}

/// The .app folder which holds this executable.
pub fn bundle_of(exe: &Path) -> Result<PathBuf, String> {
    let app = exe
        .parent()
        .filter(|p| p.ends_with("Contents/MacOS"))
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or("Updates only work from PlausibleOS.app.")?;
    if app
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err("Move PlausibleOS to Applications and open it again.".into());
    }
    Ok(app.to_path_buf())
}

/// Download beside the app, verify, then swap the two folders by rename. Any
/// failure leaves the installed app where it was.
pub fn install(
    update: &Manifest,
    current: &str,
    app: &Path,
    download: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if !newer(&update.version, current) {
        return Err("That release is not newer than this one.".into());
    }
    let parent = app
        .parent()
        .ok_or("Updates only work from PlausibleOS.app.")?;
    let stage = parent.join(".PlausibleOS-update");
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir(&stage)
        .map_err(|_| "Cannot write beside PlausibleOS.app. Move it to Applications.")?;
    let result = unpack(update, app, &stage, download).and_then(|fresh| {
        let previous = stage.join("previous.app");
        fs::rename(app, &previous).map_err(|e| format!("Could not replace the app: {e}"))?;
        fs::rename(&fresh, app).map_err(|e| {
            let _ = fs::rename(&previous, app);
            format!("Could not replace the app: {e}")
        })
    });
    // Keep the old copy if putting it back failed.
    if app.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

fn unpack(
    update: &Manifest,
    installed: &Path,
    stage: &Path,
    download: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let archive = stage.join("update.zip");
    download(&archive)?;
    let size = fs::metadata(&archive).map_err(|_| "The download is missing.")?;
    if size.len() != update.size {
        return Err("The download is incomplete.".into());
    }
    update.verify_archive(&fs::read(&archive).map_err(|e| e.to_string())?)?;
    run(Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(stage))
    .map_err(|_| "Could not unpack the update.")?;
    let fresh = stage.join("PlausibleOS.app");
    let plist = fresh.join("Contents/Info.plist");
    let value = |key: &str| {
        run(Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(&plist))
        .map(|text| text.trim().to_owned())
    };
    if !fs::symlink_metadata(&fresh).is_ok_and(|m| m.is_dir())
        || value("CFBundleIdentifier").ok().as_deref() != Some(APP)
        || value("CFBundleShortVersionString").ok().as_ref() != Some(&update.version)
    {
        return Err("The update does not contain the signed release.".into());
    }
    let mut verify = Command::new("/usr/bin/codesign");
    verify.args(["--verify", "--deep", "--strict"]);
    // A Developer ID copy only accepts a successor from the same team.
    if let Some(team) = team(installed) {
        verify.arg(format!(
            "-R=anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ));
    }
    run(verify.arg(&fresh)).map_err(|_| "The update's code signature is not valid.")?;
    Ok(fresh)
}

fn team(app: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(app)
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .filter(|team| team.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_owned)
}

fn run(command: &mut Command) -> Result<String, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests;
