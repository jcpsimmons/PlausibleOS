//! PMINIT.C GetSettings/ReadConfigFile, PMWPROCS.C's WriteGroupsSection
//! and PMGSEG.C SaveGroup. The native profile stores its groups inline in
//! UTF-8. It omits icon bitplanes, which are available in the app resources.
//! This is a private app format, deliberately distinct from binary .GRP files.

use super::*;
use crate::kernel::{read_file, write_file};
use std::fmt::Write;

const LEGACY: &str = "; PlausibleOS Program Manager 1";
const PI_LAYOUT: &str = "; PlausibleOS Program Manager 2";
const BROWSER_LAYOUT: &str = "; PlausibleOS Program Manager 3";
const WEBRING_LAYOUT: &str = "; PlausibleOS Program Manager 4";
const SHAREWARE_LAYOUT: &str = "; PlausibleOS Program Manager 5";
const HEADER: &str = "; PlausibleOS Program Manager 6";
const LIMIT: usize = 2 * 1024 * 1024;

// PMGSEG.C WriteINIFile and PMINIT.C ReadConfigFile. Save the normal
// window bounds plus SW_SHOWNORMAL (1) or SW_SHOWMAXIMIZED (3). The host
// clamps this validated rectangle to the current desktop before use.
pub(super) fn valid_placement(r: Rect) -> bool {
    r.x >= 0 && r.y >= 0 && r.w >= 360 && r.h >= 240 && r.right() <= 32767 && r.bottom() <= 32767
}

fn parse_placement(line: &str) -> Option<(Rect, bool)> {
    let mut words = line.strip_prefix("Window=")?.split_whitespace();
    let mut value = || words.next()?.parse::<i16>().ok().map(i32::from);
    let (left, top) = (value()?, value()?);
    let r = Rect::new(left, top, value()? - left, value()? - top);
    let max = match value()? {
        1 => false,
        3 => true,
        _ => return None,
    };
    (words.next().is_none() && valid_placement(r)).then_some((r, max))
}

pub(super) struct Profile {
    path: PathBuf,
    loaded: Option<String>,
    initial: String,
}

impl Manager {
    /// Keep the source-build groups unchanged for classic VGA captures.
    pub(crate) fn native() -> Self {
        let mut manager = Self::default();
        manager.install(Kind::Pi);
        manager.install(Kind::Browser);
        manager.install(Kind::Webring);
        manager.install(Kind::Shareware);
        manager.replace_dead_games();
        // The stock group has nothing left in it once the dead pair is gone.
        manager.add_originals();
        manager.watch_apps();
        manager
    }

    // Every original holds a place in a new profile's Games group. A saved
    // layout gains later ones in `parse`, once, by its version.
    fn add_originals(&mut self) {
        if let Some(group) = self.games_group() {
            for game in Game::ALL {
                let target = Target::Native(Kind::Game(game));
                if !group.items.iter().any(|item| item.target == target) {
                    let n = group.items.len() as i32;
                    let mut item = Shortcut::new(target);
                    (item.x, item.y) = (item.x + n % 6 * STEP_X, n / 6 * STEP_Y);
                    group.items.push(item);
                }
            }
        }
    }

    fn games_group(&mut self) -> Option<&mut Group> {
        self.groups
            .iter_mut()
            .find(|g| g.name.eq_ignore_ascii_case("Games"))
    }

    // The stock Solitaire and Minesweeper shortcuts launch nothing. Hand
    // their places to the originals, or drop them when those already exist.
    fn replace_dead_games(&mut self) {
        let dead = [
            (Target::Solitaire, Game::Patience),
            (Target::Minesweeper, Game::Declassify),
        ];
        for (old, game) in dead {
            let new = Target::Native(Kind::Game(game));
            for group in &mut self.groups {
                let mut placed = group.items.iter().any(|item| item.target == new);
                group.items.retain_mut(|item| {
                    if item.target != old {
                        return true;
                    }
                    if placed {
                        return false;
                    }
                    placed = true;
                    item.target = new;
                    if item.name == old.name() {
                        item.name = new.name().into();
                    }
                    true
                });
            }
        }
    }

    /// Start following the app catalog. Zero is never a live generation.
    fn watch_apps(&mut self) {
        self.apps_seen = Some(0);
        self.sync_apps();
    }

    fn install(&mut self, kind: Kind) {
        self.install_in("Main", kind);
    }

    fn install_in(&mut self, name: &str, kind: Kind) {
        let target = Target::Native(kind);
        if self
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .any(|item| item.target == target)
        {
            return;
        }
        let Some(id) = self
            .groups
            .iter()
            .position(|g| g.name.eq_ignore_ascii_case(name))
        else {
            return;
        };
        let group = &mut self.groups[id];
        if group.items.len() >= 50 {
            return;
        }
        let (w, h) = self.client_size;
        let frame = group.frame.unwrap_or_else(|| cascade(id, w, h));
        let mut item = Shortcut::new(target);
        (item.x, item.y) = group.vacant(frame);
        group.items.push(item);
    }

    /// The host opts into native settings by providing a file in its own
    /// Application Support folder. Headless and default instances do no I/O.
    pub fn with_settings(path: PathBuf) -> Self {
        let loaded = match crate::platform::fs::exists(&path) {
            Ok(false) => None,
            Ok(true) => match read_file(&path, LIMIT)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            {
                Some(s) => Some(s),
                None => return Self::native(),
            },
            Err(_) => return Self::native(),
        };
        let mut m = match &loaded {
            Some(s) => match Self::parse(s) {
                Some(m) => m,
                None => return Self::native(),
            },
            None => Self::native(),
        };
        m.replace_dead_games();
        // Opening an old layout alone must not write a migrated profile.
        // With Save Settings off the saved group records pass through as is.
        let initial = if m.save_settings {
            m.encode()
        } else {
            loaded.clone().unwrap_or_else(|| m.encode())
        };
        m.profile = Some(Profile {
            path,
            loaded,
            initial,
        });
        m.watch_apps();
        m
    }

    fn encode(&self) -> String {
        // A disabled Save Settings keeps the old group records verbatim,
        // including their version. Upgrade only when saving new records.
        let header = if !self.save_settings
            && let Some(old) = self.profile.as_ref().and_then(|p| p.loaded.as_deref())
            && let Some(version) = old.lines().next()
        {
            version
        } else {
            HEADER
        };
        let mut s = format!(
            "{header}\n[Settings]\nAutoArrange={}\nMinOnRun={}\nSaveSettings={}\n",
            self.auto_arrange as u8, self.min_on_run as u8, self.save_settings as u8
        );
        if !self.save_settings {
            // Keep the prior Window and Groups records intact while
            // persisting changes to the Options check marks.
            if let Some(old) = self.profile.as_ref().and_then(|p| p.loaded.as_deref()) {
                for line in old.lines().skip(5) {
                    let _ = writeln!(s, "{line}");
                }
            }
            return s;
        }
        if let Some((r, max)) = self.placement {
            let _ = writeln!(
                s,
                "Window={} {} {} {} {}",
                r.x,
                r.y,
                r.right(),
                r.bottom(),
                if max { 3 } else { 1 }
            );
        }
        s.push_str("[Groups]\nOrder=");
        for i in &self.stack {
            let _ = write!(s, "{} ", i + 1);
        }
        let _ = writeln!(s, "\nMaximized={}", self.maximized as u8);
        for g in &self.groups {
            let r = g.frame.unwrap_or_default();
            let _ = writeln!(
                s,
                "Group={}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.x, r.y, r.w, r.h, g.minimized as u8, g.icon_slot, g.name
            );
            if !g.file.is_empty() {
                let _ = writeln!(s, "GroupFile={}", g.file);
            }
            for t in &g.items {
                let _ = writeln!(
                    s,
                    "Item={}\t{}\t{}\t{}\t{}",
                    t.x,
                    t.y,
                    t.minimized as u8,
                    t.target.command(),
                    t.name
                );
                if let Some(icon) = t.icon_kind {
                    let _ = writeln!(s, "Icon={}", Target::Native(icon).command());
                }
                if let Some(key) = t.hotkey {
                    let _ = writeln!(s, "Hotkey={}", key.0);
                }
                if !t.working_dir.is_empty() {
                    let _ = writeln!(s, "Directory={}", t.working_dir);
                }
            }
        }
        s
    }

    fn parse(s: &str) -> Option<Self> {
        fn flag(x: &str) -> Option<bool> {
            match x {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            }
        }
        fn coord(x: &str) -> Option<i32> {
            x.parse::<i32>().ok().filter(|v| (0..=32767).contains(v))
        }
        fn title(x: &str) -> Option<String> {
            (!x.trim().is_empty() && !x.chars().any(char::is_control) && x.chars().count() <= 128)
                .then(|| x.to_owned())
        }
        let mut lines = s.lines();
        let version = lines.next()?;
        if !matches!(
            version,
            LEGACY | PI_LAYOUT | BROWSER_LAYOUT | WEBRING_LAYOUT | SHAREWARE_LAYOUT | HEADER
        ) || lines.next()? != "[Settings]"
        {
            return None;
        }
        let mut m = Self::default();
        m.auto_arrange = flag(lines.next()?.strip_prefix("AutoArrange=")?)?;
        m.min_on_run = flag(lines.next()?.strip_prefix("MinOnRun=")?)?;
        m.save_settings = flag(lines.next()?.strip_prefix("SaveSettings=")?)?;
        let mut section = lines.next();
        if let Some(line) = section
            && line.starts_with("Window=")
        {
            // An invalid frame falls back to CW_USEDEFAULT without losing
            // the other valid settings, as in ReadConfigFile.
            m.placement = parse_placement(line);
            section = lines.next()
        }
        match section {
            None => {
                m.install(Kind::Pi);
                m.install(Kind::Browser);
                m.install(Kind::Webring);
                m.install(Kind::Shareware);
                m.install_in("Games", Kind::Game(Game::Ski));
                return Some(m);
            }
            Some("[Groups]") => {}
            _ => return None,
        }
        m.stack.clear();
        m.groups.clear();
        for i in lines.next()?.strip_prefix("Order=")?.split_whitespace() {
            let id = i.parse::<usize>().ok()?.checked_sub(1)?;
            if id >= 40 || m.stack.contains(&id) {
                return None;
            }
            m.stack.push(id);
        }
        m.maximized = flag(lines.next()?.strip_prefix("Maximized=")?)?;
        for line in lines {
            let (key, value) = line.split_once('=')?;
            let mut fields = value.split('\t');
            match key {
                "Group" if m.groups.len() < 40 => {
                    let frame = Rect::new(
                        coord(fields.next()?)?,
                        coord(fields.next()?)?,
                        coord(fields.next()?)?,
                        coord(fields.next()?)?,
                    );
                    let minimized = flag(fields.next()?)?;
                    let icon_slot = coord(fields.next()?)? as usize;
                    let name = title(fields.next()?)?;
                    let mut g = Group::new(&name);
                    g.frame = (!frame.is_empty()).then_some(frame);
                    g.minimized = minimized;
                    g.icon_slot = icon_slot;
                    m.groups.push(g);
                }
                "Item" => {
                    let g = m.groups.last_mut()?;
                    if g.items.len() >= 50 {
                        return None;
                    }
                    g.items.push(Shortcut {
                        x: coord(fields.next()?)?,
                        y: coord(fields.next()?)?,
                        minimized: flag(fields.next()?)?,
                        target: Target::saved(fields.next()?)?,
                        name: title(fields.next()?)?,
                        icon_kind: None,
                        hotkey: None,
                        working_dir: String::new(),
                    });
                }
                "GroupFile" => m.groups.last_mut()?.file = title(fields.next()?)?,
                "Icon" => {
                    m.groups.last_mut()?.items.last_mut()?.icon_kind =
                        Some(resolve(fields.next()?)?)
                }
                "Hotkey" => {
                    m.groups.last_mut()?.items.last_mut()?.hotkey =
                        Some(HotKey::from_profile(fields.next()?)?)
                }
                "Directory" => {
                    m.groups.last_mut()?.items.last_mut()?.working_dir = title(fields.next()?)?
                }
                _ => return None,
            }
            if fields.next().is_some() {
                return None;
            }
        }
        if m.groups.is_empty()
            || m.stack.len() != m.groups.len()
            || m.stack.iter().any(|&n| n >= m.groups.len())
        {
            return None;
        }
        // Add only shortcuts introduced after this layout was written.
        // A missing older shortcut may have been deliberately deleted.
        if version == LEGACY {
            m.install(Kind::Pi);
        }
        if matches!(version, LEGACY | PI_LAYOUT) {
            m.install(Kind::Browser);
        }
        if !matches!(version, WEBRING_LAYOUT | SHAREWARE_LAYOUT | HEADER) {
            m.install(Kind::Webring);
        }
        if !matches!(version, SHAREWARE_LAYOUT | HEADER) {
            m.install(Kind::Shareware);
        }
        if version != HEADER {
            m.install_in("Games", Kind::Game(Game::Ski));
        }
        Some(m)
    }

    fn store(&self) -> Result<(), String> {
        let Some(p) = &self.profile else {
            return Ok(());
        };
        let current = self.encode();
        if current == p.initial {
            return Ok(());
        }
        // Do not replace an externally changed profile or one we couldn't
        // understand. The kernel checks file identity during atomic writes.
        match &p.loaded {
            None if crate::platform::fs::exists(&p.path).unwrap_or(true) => {
                return Err("Settings already exist.".into());
            }
            Some(old) if read_file(&p.path, LIMIT)? != old.as_bytes() => {
                return Err("Settings changed in another session.".into());
            }
            _ => {}
        }
        if let Some(parent) = p.path.parent() {
            crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_file(&p.path, current.as_bytes())
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let Err(err) = self.store()
        {
            eprintln!("Could not save Program Manager settings. {err}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_roundtrip_and_invalid_profiles() {
        let mut shell = Manager::default();
        shell.minimize(1);
        let item = &mut shell.groups[3].items[0];
        item.name = "Worksheets ①".into();
        item.working_dir = "Ά".repeat(128);
        item.hotkey = Some(HotKey(0x658));
        item.icon_kind = Some(Kind::Calc);
        shell.groups[3].file = "DRAFTS.GRP".into();
        shell.arrange_groups(true, 504, 290);
        shell.min_on_run = true;
        let saved = shell.encode();
        let restored = Manager::parse(&saved).unwrap();
        assert_eq!(saved, restored.encode());
        assert!(Manager::parse(&saved.replace("Order=1", "Order=99")).is_none());
        assert!(Manager::parse(&saved.replace("WINFILE.EXE", "unknown")).is_none());
        assert!(Manager::parse("unrecognized").is_none());
    }
    #[test]
    fn migrate_legacy_main_once_without_moving_existing_icons() {
        let path = std::env::temp_dir().join(format!(
            "plausible-pi-layout-{}-{:?}.ini",
            std::process::id(),
            std::thread::current().id()
        ));
        let original = Manager::default();
        let old = original.encode().replacen(HEADER, LEGACY, 1);
        std::fs::write(&path, &old).unwrap();
        {
            let shell = Manager::with_settings(path.clone());
            let items = &shell.groups[3].items;
            assert_eq!(items.len(), 12);
            for (a, b) in items.iter().zip(&original.groups[3].items) {
                assert_eq!((a.target, a.x, a.y), (b.target, b.x, b.y));
            }
            assert_eq!(items[10].target, Target::Native(Kind::Webring));
            assert_eq!(items[11].target, Target::Native(Kind::Shareware));
            let browser = &items[9];
            assert_eq!(
                (browser.target, browser.x, browser.y),
                (Target::Native(Kind::Browser), 246, 72)
            );
            let pi = &items[8];
            assert_eq!((pi.target, pi.x, pi.y), (Target::Native(Kind::Pi), 171, 72));
            assert!(matches!(
                run::command("PI", false),
                Some(Action::Launch(Kind::Pi))
            ));
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        {
            let mut shell = Manager::with_settings(path.clone());
            shell.groups[3].items.truncate(8);
        }
        let restored = Manager::with_settings(path.clone());
        assert!(restored.icon_rect(Kind::Pi, 504, 290).is_none());
        assert!(restored.icon_rect(Kind::Browser, 504, 290).is_none());
        drop(restored);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn existing_pi_layout_only_gains_the_browser() {
        let old = Manager::default().encode().replacen(HEADER, PI_LAYOUT, 1);
        let upgraded = Manager::parse(&old).unwrap();
        assert!(upgraded.icon_rect(Kind::Pi, 504, 290).is_none());
        assert!(upgraded.icon_rect(Kind::Browser, 504, 290).is_some());
        for name in [
            "JANUS",
            "janus.exe",
            "BROWSER",
            "browser.exe",
            "Web Browser",
        ] {
            assert!(matches!(
                run::command(name, false),
                Some(Action::Launch(Kind::Browser))
            ));
        }
        let mut moved = Manager::native();
        let item = moved.groups[3].items.pop().unwrap();
        moved.groups[2].items.push(item);
        let upgraded = Manager::parse(&moved.encode().replacen(HEADER, PI_LAYOUT, 1)).unwrap();
        assert_eq!(upgraded.encode(), moved.encode());
    }

    #[test]
    fn an_older_layout_gains_shareware_once() {
        let old = Manager::default()
            .encode()
            .replacen(HEADER, BROWSER_LAYOUT, 1);
        let mut upgraded = Manager::parse(&old).unwrap();
        assert!(upgraded.icon_rect(Kind::Shareware, 504, 290).is_some());
        assert!(upgraded.icon_rect(Kind::Browser, 504, 290).is_none());
        // Deleted after the upgrade, it stays deleted.
        upgraded.groups[3]
            .items
            .retain(|t| t.target != Target::Native(Kind::Shareware));
        let saved = Manager::parse(&upgraded.encode()).unwrap();
        assert!(saved.icon_rect(Kind::Shareware, 504, 290).is_none());
    }

    #[test]
    fn dead_game_shortcuts_become_the_originals() {
        let games = |m: &Manager| -> Vec<(Target, String)> {
            let group = m.groups.iter().find(|g| g.name == "Games").unwrap();
            group
                .items
                .iter()
                .map(|i| (i.target, i.name.clone()))
                .collect()
        };
        let originals: Vec<_> = Game::ALL
            .iter()
            .map(|&g| (Target::Native(Kind::Game(g)), g.info().name.to_string()))
            .collect();
        assert_eq!(games(&Manager::native()), originals);
        // The reference desktop keeps the stock pair for the VGA captures.
        assert_eq!(games(&Manager::default())[0].0, Target::Solitaire);

        // A layout saved by an earlier build is upgraded in place.
        let path = std::env::temp_dir().join(format!(
            "plausible-games-layout-{}-{:?}.ini",
            std::process::id(),
            std::thread::current().id()
        ));
        let old = Manager::default()
            .encode()
            .replacen(HEADER, SHAREWARE_LAYOUT, 1);
        std::fs::write(&path, &old).unwrap();
        let upgraded = Manager::with_settings(path.clone());
        assert_eq!(games(&upgraded), originals);
        drop(upgraded);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        std::fs::remove_file(path).unwrap();
        for name in [
            "PATIENCE",
            "Janus Patience",
            "declass.exe",
            "Declassify",
            "SKI.EXE",
            "Plausible Ski",
        ] {
            assert!(matches!(
                run::command(name, false),
                Some(Action::Launch(Kind::Game(_)))
            ));
        }
    }

    #[test]
    fn an_older_layout_gains_plausible_ski_once() {
        let ski = Target::Native(Kind::Game(Game::Ski));
        let count = |m: &Manager| {
            let items = m.groups.iter().flat_map(|g| &g.items);
            items.filter(|i| i.target == ski).count()
        };
        let older = |m: &Manager| m.encode().replacen(HEADER, SHAREWARE_LAYOUT, 1);
        let path = std::env::temp_dir().join(format!(
            "plausible-ski-layout-{}-{:?}.ini",
            std::process::id(),
            std::thread::current().id()
        ));
        let mut before = Manager::native();
        before
            .games_group()
            .unwrap()
            .items
            .retain(|i| i.target != ski);
        std::fs::write(&path, older(&before)).unwrap();
        {
            let mut upgraded = Manager::with_settings(path.clone());
            assert_eq!(count(&upgraded), 1);
            // Deleted after the upgrade, the originals stay deleted.
            upgraded.games_group().unwrap().items.clear();
        }
        let saved = Manager::with_settings(path.clone());
        assert!(saved.profile.is_some());
        let games = saved.groups.iter().find(|g| g.name == "Games").unwrap();
        assert!(games.items.is_empty());
        drop(saved);
        std::fs::remove_file(path).unwrap();

        // One moved to another group is not added a second time.
        let mut moved = Manager::native();
        let item = moved.games_group().unwrap().items.pop().unwrap();
        assert_eq!(item.target, ski);
        moved.groups[3].items.push(item);
        assert_eq!(count(&Manager::parse(&older(&moved)).unwrap()), 1);

        // A full group is left as it was, so the layout still loads.
        let group = before.games_group().unwrap();
        while group.items.len() < 50 {
            group.items.push(Shortcut::new(Target::Native(Kind::Calc)));
        }
        let full = Manager::parse(&older(&before)).unwrap();
        assert_eq!(count(&full), 0);
        assert!(Manager::parse(&full.encode()).is_some());
    }

    #[test]
    fn host_profile_is_opt_in() {
        let path = std::env::temp_dir().join(format!(
            "plausible-profile-{}-{:?}.ini",
            std::process::id(),
            std::thread::current().id()
        ));
        assert!(!path.exists());
        let bounds = Rect::new(30, 12, 512, 336);
        {
            let mut pm = Manager::with_settings(path.clone());
            pm.save_placement(bounds, true);
            pm.min_on_run = true;
            pm.restore(2);
        }
        {
            let mut pm = Manager::with_settings(path.clone());
            assert!(pm.min_on_run);
            assert_eq!(pm.placement(), Some((bounds, true)));
            assert_eq!(pm.active(), 2);
            pm.save_settings = false;
            pm.save_placement(Rect::new(5, 4, 411, 294), false);
            pm.restore(1);
        }
        let pm = Manager::with_settings(path.clone());
        assert!(!pm.save_settings);
        assert_eq!(pm.placement(), Some((bounds, true)));
        assert_eq!(pm.active(), 2);
        drop(pm);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn read_config_file_accepts_legacy_profile_and_rejects_bad_window_only() {
        let mut pm = Manager::default();
        pm.restore(2);
        let old = pm.encode();
        assert_eq!(Manager::parse(&old).unwrap().placement(), None);
        pm.save_placement(Rect::new(68, 48, 512, 336), false);
        assert!(pm.encode().contains("Window=68 48 580 384 1\n"));
        for bad in [
            "10 10 25 40 1",
            "-90 0 544 325 3",
            "99 32 440 400 3",
            "40 40 559 340 0",
            "400000 20 511 261 0",
            "empty",
        ] {
            let damaged = old.replace("[Groups]", &format!("Window={bad}\n[Groups]"));
            let restored = Manager::parse(&damaged).unwrap();
            assert_eq!(restored.placement(), None);
            assert_eq!(restored.active(), 2);
        }
    }
}
