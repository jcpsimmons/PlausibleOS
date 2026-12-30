//! Print the catalog entry for a package, ready to paste into
//! `catalog/index.json`. `cargo run --example catalog_entry -- app.pos`
use plausibleos::shareware::registry::Entry;

fn main() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: catalog_entry FILE.pos")?;
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let entry = Entry::describe(&bytes)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?
    );
    Ok(())
}
