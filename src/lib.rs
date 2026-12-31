pub mod accessories;
pub mod api;
pub mod apps;
pub mod assets;
mod brand;
pub mod browser;
pub mod calc;
pub mod chrome;
pub mod commdlg;
pub mod control;
pub mod desktop;
pub mod files;
pub mod games;
pub mod gdi;
pub mod help;
#[cfg(target_os = "macos")]
pub mod host;
#[cfg(not(any(target_os = "macos", target_family = "wasm")))]
#[path = "host/portable.rs"]
pub mod host;
pub mod icons;
pub mod kernel;
#[path = "host/layout.rs"]
mod layout;
pub mod mainapps;
pub mod manager;
pub mod media;
pub mod menu;
pub mod notepad;
pub mod organizer;
pub mod paint;
pub mod pi;
pub mod platform;
pub mod pointer;
mod present;
pub mod printing;
pub mod shareware;
pub mod sound;
pub mod update;
#[cfg(target_family = "wasm")]
pub mod web;
pub mod write;
