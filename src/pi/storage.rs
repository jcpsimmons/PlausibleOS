//! Native replacement for PI.INI [Endpoint]. The on-disk schema deliberately
//! has no API key field. Each Keychain secret also records its exact endpoint,
//! so changing an address in Pi.json cannot redirect credentials.
use super::Provider;
use crate::kernel::{read_file, write_file};
use crate::platform::fs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const LIMIT: usize = 1024 * 1024;
const INVALID: &str = "Invalid Pi.json. Check your saved providers.";
const LOCKED: &str = "Could not access Pi credentials in Keychain.";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    active: usize,
    providers: Vec<Entry>,
    account: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    url: String,
    model: String,
}
#[derive(Serialize, Deserialize)]
struct Secret {
    name: String,
    url: String,
    key: String,
}

trait Vault {
    fn get(&self, account: &str) -> Result<Vec<u8>, String>;
    fn put(&self, account: &str, bytes: &[u8]) -> Result<(), String>;
    fn remove(&self, account: &str);
    /// An account can outlive its secrets when they are only in memory.
    fn forgets(&self) -> bool {
        false
    }
}

struct Keychain;
#[cfg(target_os = "macos")]
const SERVICE: &str = "PlausibleOS Pi";

#[cfg(target_os = "macos")]
impl Vault for Keychain {
    fn get(&self, account: &str) -> Result<Vec<u8>, String> {
        security_framework::passwords::get_generic_password(SERVICE, account)
            .map_err(|_| LOCKED.into())
    }
    fn put(&self, account: &str, bytes: &[u8]) -> Result<(), String> {
        security_framework::passwords::set_generic_password(SERVICE, account, bytes)
            .map_err(|_| LOCKED.into())
    }
    fn remove(&self, account: &str) {
        // The new profile has already committed. A locked Keychain may leave
        // an unreferenced old item, but must never undo a successful save.
        let _ = security_framework::passwords::delete_generic_password(SERVICE, account);
    }
}
#[cfg(not(target_os = "macos"))]
impl Vault for Keychain {
    fn get(&self, account: &str) -> Result<Vec<u8>, String> {
        SESSION.with_borrow(|keys| keys.get(account).cloned().ok_or_else(|| LOCKED.into()))
    }
    fn put(&self, account: &str, bytes: &[u8]) -> Result<(), String> {
        SESSION.with_borrow_mut(|keys| keys.insert(account.into(), bytes.into()));
        Ok(())
    }
    fn remove(&self, account: &str) {
        SESSION.with_borrow_mut(|keys| keys.remove(account));
    }
    fn forgets(&self) -> bool {
        true
    }
}

// Without Keychain, keep keys in memory on the event thread. Pi.json never
// contains one, and closing the app or browser tab discards them.
#[cfg(not(target_os = "macos"))]
thread_local! {
    static SESSION: std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>> =
        Default::default();
}

fn path() -> Result<PathBuf, String> {
    crate::platform::settings()
        .filter(|dir| dir.has_root())
        .map(|dir| dir.join("Pi.json"))
        .ok_or_else(|| "Cannot find the Pi settings folder.".into())
}

fn read(path: &Path) -> Result<Profile, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Profile::default()),
        Err(_) => return Err("Cannot open Pi.json.".into()),
        Ok(_) => {}
    }
    let profile: Profile = serde_json::from_slice(&read_file(path, LIMIT)?).map_err(|_| INVALID)?;
    if profile.active >= profile.providers.len().max(1)
        || profile
            .account
            .as_ref()
            .is_some_and(|s| s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(INVALID.into());
    }
    Ok(profile)
}

fn check(providers: &[Provider]) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for p in providers {
        if p.name.trim().is_empty()
            || p.model.trim().is_empty()
            || p.name.chars().chain(p.model.chars()).any(char::is_control)
            || !names.insert(p.name.trim().to_ascii_lowercase())
            || super::backend::validate(p).is_err()
        {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

fn restore(path: &Path, vault: &impl Vault) -> Result<(Vec<Provider>, usize), String> {
    let profile = read(path)?;
    let mut providers: Vec<_> = profile
        .providers
        .into_iter()
        .map(|e| Provider {
            name: e.name,
            url: e.url,
            model: e.model,
            key: String::new(),
        })
        .collect();
    if let Some(account) = profile.account {
        let secrets: Vec<Secret> = match vault.get(&account) {
            Err(_) if vault.forgets() => vec![],
            bytes => serde_json::from_slice(&bytes?).map_err(|_| LOCKED)?,
        };
        for secret in secrets {
            let p = providers
                .iter_mut()
                .find(|p| p.name == secret.name && p.url == secret.url)
                .ok_or(INVALID)?;
            p.key = secret.key;
        }
    }
    check(&providers)?;
    Ok((providers, profile.active))
}

fn store(
    path: &Path,
    vault: &impl Vault,
    providers: &[Provider],
    active: usize,
) -> Result<(), String> {
    if active >= providers.len().max(1) {
        return Err(INVALID.into());
    }
    check(providers)?;
    let old = read(path)?;
    let mut secrets = Vec::new();
    let mut profile = Profile {
        active,
        ..Profile::default()
    };
    for p in providers {
        profile.providers.push(Entry {
            name: p.name.clone(),
            url: p.url.clone(),
            model: p.model.clone(),
        });
        if !p.key.is_empty() {
            secrets.push(Secret {
                name: p.name.clone(),
                url: p.url.clone(),
                key: p.key.clone(),
            });
        }
    }
    if !secrets.is_empty() {
        let id = crate::platform::random().map_err(|_| "Cannot allocate a Pi Keychain account.")?;
        profile.account = Some(format!("{id:032x}"));
    }
    let bytes = serde_json::to_vec_pretty(&profile).map_err(|_| INVALID)?;
    if bytes.len() > LIMIT {
        return Err("Too many saved Pi providers.".into());
    }
    fs::create_dir_all(path.parent().ok_or(INVALID)?)
        .map_err(|_| "Cannot create Pi settings folder.")?;
    // Stage credentials under a new account first. Failed metadata writes
    // leave the old account intact and clean up only this new generation.
    if let Some(id) = &profile.account {
        vault.put(id, &serde_json::to_vec(&secrets).map_err(|_| LOCKED)?)?;
    }
    if let Err(e) = write_file(path, &bytes) {
        if let Some(id) = &profile.account {
            vault.remove(id);
        }
        return Err(e);
    }
    if let Some(id) = old.account {
        vault.remove(&id);
    }
    Ok(())
}

pub(super) fn load() -> Result<(Vec<Provider>, usize), String> {
    restore(&path()?, &Keychain)
}

pub(super) fn save(providers: &[Provider], active: usize) -> Result<(), String> {
    store(&path()?, &Keychain, providers, active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        os::unix::fs::PermissionsExt,
    };

    #[derive(Default)]
    struct Mock {
        locked: Cell<bool>,
        data: RefCell<HashMap<String, Vec<u8>>>,
    }
    impl Vault for Mock {
        fn get(&self, account: &str) -> Result<Vec<u8>, String> {
            self.data
                .borrow()
                .get(account)
                .cloned()
                .ok_or_else(|| LOCKED.into())
        }
        fn put(&self, account: &str, bytes: &[u8]) -> Result<(), String> {
            if self.locked.get() {
                return Err(LOCKED.into());
            }
            self.data.borrow_mut().insert(account.into(), bytes.into());
            Ok(())
        }
        fn remove(&self, account: &str) {
            self.data.borrow_mut().remove(account);
        }
    }

    #[test]
    fn profiles_bind_keys_to_their_endpoint_and_rollback_failed_saves() {
        let vault = Mock::default();
        let dir = std::env::temp_dir().join(format!(
            "plausible-pi-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("Pi.json");
        assert!(restore(&file, &vault).unwrap().0.is_empty());
        let mut profiles = [
            Provider {
                name: "Local".into(),
                url: "http://127.0.0.1:11434/v1".into(),
                model: "tiny".into(),
                key: String::new(),
            },
            Provider {
                name: "Remote".into(),
                url: "https://example.org/v1".into(),
                model: "test".into(),
                key: "fake-secret".into(),
            },
        ];
        store(&file, &vault, &profiles, 1).unwrap();
        let before = fs::read_to_string(&file).unwrap();
        assert!(!before.contains("fake-secret"));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
        let (saved, active) = restore(&file, &vault).unwrap();
        assert!(saved == profiles);
        assert_eq!(active, 1);
        fs::write(&file, before.replace("example.org", "other.example")).unwrap();
        assert!(restore(&file, &vault).is_err());
        fs::write(&file, &before).unwrap();
        profiles[1].key = "rotated-secret".into();
        vault.locked.set(true);
        assert!(store(&file, &vault, &profiles, 0).is_err());
        vault.locked.set(false);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        assert!(store(&file, &vault, &profiles, 0).is_err());
        assert_eq!(vault.data.borrow().len(), 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        assert!(restore(&file, &vault).unwrap().0 == saved);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        store(&file, &vault, &profiles, 0).unwrap();
        assert!(restore(&file, &vault).unwrap().0 == profiles);
        assert_eq!(vault.data.borrow().len(), 1);
        store(&file, &vault, &profiles[..1], 0).unwrap();
        assert!(vault.data.borrow().is_empty());
        store(&file, &vault, &[], 0).unwrap();
        assert!(restore(&file, &vault).unwrap().0.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
