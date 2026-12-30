use super::*;
use ed25519_dalek::{Signer, SigningKey};

#[cfg(target_os = "macos")]
struct Scratch(PathBuf);
#[cfg(target_os = "macos")]
impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("plausible-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
#[cfg(target_os = "macos")]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

fn signed(manifest: &Manifest) -> (Vec<u8>, Vec<u8>) {
    let text = serde_json::to_vec(manifest).unwrap();
    let signature = hex(&key().sign(&text).to_bytes()).into_bytes();
    (text, signature)
}

fn verify(text: &[u8], signature: &[u8]) -> Result<Manifest, String> {
    verify_manifest(text, signature, key().verifying_key().as_bytes())
}

/// A minimal ad-hoc signed bundle. /usr/bin/true stands in for the app.
#[cfg(target_os = "macos")]
fn bundle(folder: &Path, version: &str) -> PathBuf {
    let app = folder.join("PlausibleOS.app");
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::copy("/usr/bin/true", app.join("Contents/MacOS/PlausibleOS")).unwrap();
    let plist = include_str!("../../resources/Info.plist").replace("0.0.0", version);
    fs::write(app.join("Contents/Info.plist"), plist).unwrap();
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))
    .unwrap();
    app
}

#[cfg(target_os = "macos")]
fn archive(folder: &Path, version: &str) -> Vec<u8> {
    let app = bundle(folder, version);
    let zip = folder.join("release.zip");
    run(Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent", "--norsrc"])
        .arg(&app)
        .arg(&zip))
    .unwrap();
    fs::read(zip).unwrap()
}

#[cfg(target_os = "macos")]
fn installed_version(app: &Path) -> String {
    let plist = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    let (_, rest) = plist
        .split_once("CFBundleShortVersionString</key><string>")
        .unwrap();
    rest.split('<').next().unwrap().to_owned()
}

#[test]
fn versions_compare_numerically() {
    assert!(newer("0.1.1", "0.1.0"));
    assert!(newer("0.10.0", "0.9.9"));
    assert!(newer("1.0.0", "0.99.99"));
    assert!(!newer("0.1.0", "0.1.0"));
    assert!(!newer("0.0.9", "0.1.0"));
    for bad in [
        "",
        "1.0",
        "1.0.0.0",
        "v1.0.0",
        "1.0.0-rc1",
        "1.+2.0",
        "1..0",
    ] {
        assert_eq!(parse_version(bad), None, "{bad}");
        assert!(!newer(bad, "0.1.0"), "{bad}");
    }
    assert!(parse_version(VERSION).is_some());
}

#[test]
fn the_compiled_public_key_is_usable() {
    let key = VerifyingKey::from_bytes(&PUBLIC_KEY).unwrap();
    assert!(!key.is_weak());
}

#[test]
fn a_good_signature_is_accepted() {
    let manifest = Manifest::describe("0.2.0", "PlausibleOS-arm64.zip", b"archive");
    let (text, signature) = signed(&manifest);
    assert_eq!(verify(&text, &signature).unwrap(), manifest);
    manifest.verify_archive(b"archive").unwrap();
}

#[test]
fn a_bad_signature_is_rejected() {
    let manifest = Manifest::describe("0.2.0", "PlausibleOS-arm64.zip", b"archive");
    let (mut text, signature) = signed(&manifest);
    let other = hex(&SigningKey::from_bytes(&[8; 32]).sign(&text).to_bytes());
    assert!(verify(&text, other.as_bytes()).is_err());
    assert!(verify(&text, b"not hex").is_err());
    assert!(verify(&text, &signature[..64]).is_err());
    assert!(verify_manifest(&text, &signature, &PUBLIC_KEY).is_err());
    // Relabeling the version after signing breaks the signature.
    let at = text.windows(5).position(|w| w == b"0.2.0").unwrap();
    text[at] = b'9';
    assert!(verify(&text, &signature).is_err());
}

#[test]
fn a_signed_manifest_cannot_name_a_path() {
    for file in ["../evil.zip", "a/b.zip", ".hidden", ""] {
        let (text, signature) = signed(&Manifest::describe("0.2.0", file, b"x"));
        assert!(verify(&text, &signature).is_err(), "{file}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_verified_update_replaces_the_app() {
    let scratch = Scratch::new("good");
    let (release, home) = (scratch.0.join("release"), scratch.0.join("home"));
    fs::create_dir_all(&home).unwrap();
    let data = archive(&release, "0.2.0");
    let app = bundle(&home, "0.1.0");
    let update = Manifest::describe("0.2.0", "release.zip", &data);
    install(&update, "0.1.0", &app, |to| {
        fs::write(to, &data).map_err(|e| e.to_string())
    })
    .unwrap();
    assert_eq!(installed_version(&app), "0.2.0");
    assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn bad_downloads_and_downgrades_leave_the_app_alone() {
    let scratch = Scratch::new("bad");
    let (release, home) = (scratch.0.join("release"), scratch.0.join("home"));
    fs::create_dir_all(&home).unwrap();
    let data = archive(&release, "0.2.0");
    let app = bundle(&home, "0.1.0");
    let attempt = |update: &Manifest, current: &str, bytes: &[u8]| {
        let error = install(update, current, &app, |to| {
            fs::write(to, bytes).map_err(|e| e.to_string())
        })
        .unwrap_err();
        assert_eq!(installed_version(&app), "0.1.0");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
        error
    };
    let update = Manifest::describe("0.2.0", "release.zip", &data);
    let truncated = attempt(&update, "0.1.0", &data[..data.len() / 2]);
    assert!(truncated.contains("incomplete"), "{truncated}");
    let mut tampered = data.clone();
    tampered[data.len() / 2] ^= 1;
    assert!(attempt(&update, "0.1.0", &tampered).contains("does not match"));
    assert!(attempt(&update, "0.2.0", &data).contains("not newer"));
    assert!(attempt(&update, "0.3.0", &data).contains("not newer"));
    // A validly signed manifest that claims a newer version than the bundle.
    let relabeled = Manifest::describe("9.0.0", "release.zip", &data);
    assert!(attempt(&relabeled, "0.1.0", &data).contains("signed release"));
}

#[test]
fn only_a_real_bundle_can_update() {
    let app = bundle_of(Path::new(
        "/Applications/PlausibleOS.app/Contents/MacOS/PlausibleOS",
    ));
    assert_eq!(app.unwrap(), Path::new("/Applications/PlausibleOS.app"));
    assert!(bundle_of(Path::new("/tmp/target/debug/plausibleos")).is_err());
    assert!(
        bundle_of(Path::new(
            "/private/var/folders/x/AppTranslocation/y/PlausibleOS.app/Contents/MacOS/PlausibleOS"
        ))
        .is_err()
    );
}
