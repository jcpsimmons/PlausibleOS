//! Maintain the webring from the repository root.
//!
//!     cargo run --locked --example webring -- check          saved pages only
//!     cargo run --locked --example webring -- check --live   download every page
//!     cargo run --locked --example webring -- generate       rewrite RING.HTM
//!     cargo run --locked --example webring -- tags           print the tag table
use plausibleos::browser::ring::{self, Site};
use std::{path::Path, process::ExitCode};
use url::Url;

const REGISTRY: &str = "webring/sites.json";
const PAGE: &str = "assets/browser/RING.HTM";

/// Saved copy of a page: the bundled asset, or webring/fixtures/<id>.htm.
fn page(site: &Site, url: &Url, live: bool) -> Result<(Url, String), String> {
    if live {
        return ring::download_page(url);
    }
    if let Some(html) = ring::saved_page(url) {
        return Ok((url.clone(), html.into()));
    }
    let path = format!("webring/fixtures/{}.htm", site.id);
    std::fs::read_to_string(&path)
        .map(|html| (url.clone(), html))
        .map_err(|e| format!("No saved copy at {path}: {e}"))
}

fn picture(url: &Url, live: bool) -> Option<Vec<u8>> {
    if let Some(bytes) = ring::saved_picture(url) {
        return Some(bytes.to_vec());
    }
    live.then(|| ring::download_picture(url).ok()).flatten()
}

fn check(sites: &[Site], live: bool) -> bool {
    let mut passed = true;
    for site in sites {
        let url = Url::parse(&site.url).expect("parse_registry checked it");
        let report = match page(site, &url, live) {
            Ok((url, html)) => ring::validate(&url, &html, &|u| picture(u, live)),
            Err(why) => ring::Report {
                errors: vec![why],
                ..Default::default()
            },
        };
        let mut errors = report.errors.clone();
        if let Some(button) = &site.button {
            match url.join(button).ok().and_then(|u| picture(&u, live)) {
                Some(bytes) => errors.extend(ring::check_button(&bytes).err()),
                None if live || !button.starts_with("https://") => {
                    errors.push(format!("Button not found: {button}"))
                }
                None => println!("  warning: button not checked offline: {button}"),
            }
        }
        println!(
            "{} {}",
            if errors.is_empty() { "ok  " } else { "FAIL" },
            site.id
        );
        for warning in &report.warnings {
            println!("  warning: {warning}");
        }
        for error in &errors {
            println!("  error: {error}");
        }
        passed &= errors.is_empty();
    }
    passed
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if args == ["tags"] {
        print!("{}", ring::tag_table());
        return Ok(true);
    }
    let json = std::fs::read_to_string(Path::new(REGISTRY))
        .map_err(|e| format!("{REGISTRY}: {e}. Run this from the repository root."))?;
    let sites = ring::parse_registry(&json)?;
    match args.as_slice() {
        ["generate"] => {
            std::fs::write(PAGE, ring::render(&sites)).map_err(|e| e.to_string())?;
            println!("Wrote {PAGE} with {} sites.", sites.len());
            Ok(true)
        }
        ["check"] => Ok(check(&sites, false)),
        ["check", "--live"] => Ok(check(&sites, true)),
        _ => Err("Use check, check --live, generate or tags.".into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
