//! Release tool for the in-app updater.
//!
//!   sign_update keygen KEYFILE           create a signing key, print the public key
//!   sign_update sign ZIP VERSION OUTDIR  write the signed update manifest
//!
//! `sign` reads the hex key from UPDATE_SIGNING_KEY, or from the file named by
//! UPDATE_SIGNING_KEY_FILE. It never prints the private key.
use ed25519_dalek::{Signer, SigningKey};
use plausibleos::update::{self, Manifest};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

fn key() -> Result<SigningKey, String> {
    let text = match env::var("UPDATE_SIGNING_KEY") {
        Ok(text) if !text.trim().is_empty() => text,
        _ => {
            let path = env::var("UPDATE_SIGNING_KEY_FILE")
                .map_err(|_| "Set UPDATE_SIGNING_KEY or UPDATE_SIGNING_KEY_FILE.")?;
            fs::read_to_string(path).map_err(|e| format!("Cannot read the signing key: {e}"))?
        }
    };
    let bytes = update::unhex::<32>(text.trim()).ok_or("The signing key is not 64 hex digits.")?;
    Ok(SigningKey::from_bytes(&bytes))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["keygen", path] => {
            let mut seed = [0; 32];
            fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut seed))
                .map_err(|e| e.to_string())?;
            // Never replace a key. Installed copies only trust the old one.
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .map_err(|e| e.to_string())?;
            writeln!(file, "{}", update::hex(&seed)).map_err(|e| e.to_string())?;
            let public = SigningKey::from_bytes(&seed).verifying_key();
            println!("public key: {}", update::hex(public.as_bytes()));
            Ok(())
        }
        ["sign", zip, version, out] => {
            let key = key()?;
            if key.verifying_key().as_bytes() != &update::PUBLIC_KEY {
                return Err("This key does not match the public key compiled into the app.".into());
            }
            let data = fs::read(zip).map_err(|e| e.to_string())?;
            let file = Path::new(zip)
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("Bad archive name.")?;
            let manifest = Manifest::describe(version, file, &data);
            let text = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
            let signature = update::hex(&key.sign(&text).to_bytes());
            let parsed = update::verify_manifest(&text, signature.as_bytes(), &update::PUBLIC_KEY)?;
            parsed.verify_archive(&data)?;
            let out = Path::new(out);
            fs::write(out.join(update::MANIFEST), text).map_err(|e| e.to_string())?;
            fs::write(out.join(update::SIGNATURE), signature).map_err(|e| e.to_string())
        }
        _ => Err("usage: sign_update keygen KEYFILE | sign ZIP VERSION OUTDIR".into()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("sign_update: {error}");
        std::process::exit(1);
    }
}
