//! WIN31/CORE/SHELL/PROGMAN/PROGMAN.H and PMGSEG.C.
//! Import the built-in VGA GROUPDEF segments into the normal editable MDI
//! groups. Offsets are little-endian WORDs relative to the segment start.
//! An item is a reference to a program. Merely having an icon or a command
//! in a group does not make that program executable by the native host.
use super::*;
use crate::assets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Native(Kind),
    Solitaire,
    Minesweeper,
}

impl Target {
    pub fn parse(command: &str) -> Option<Self> {
        if command.eq_ignore_ascii_case("SOL.EXE") {
            Some(Self::Solitaire)
        } else if command.eq_ignore_ascii_case("WINMINE.EXE") {
            Some(Self::Minesweeper)
        } else {
            resolve(command).map(Self::Native)
        }
    }

    /// A saved layout may name an app that has since been removed. Accept
    /// the entry here so that it cannot cost the user the whole layout.
    pub fn saved(command: &str) -> Option<Self> {
        Self::parse(command)
            .or_else(|| crate::apps::AppId::new(command).map(|id| Self::Native(Kind::App(id))))
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::Native(Kind::App(id)) => id.as_str(),
            Self::Native(k) => program(k).command,
            Self::Solitaire => "SOL.EXE",
            Self::Minesweeper => "WINMINE.EXE",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Native(Kind::App(id)) => id.name(),
            Self::Native(k) => program(k).name,
            Self::Solitaire => "Solitaire",
            Self::Minesweeper => "Minesweeper",
        }
    }

    pub fn execute(self, minimized: bool) -> Action {
        match self {
            Self::Native(k) if minimized => Action::LaunchMinimized(k),
            Self::Native(k) => Action::Launch(k),
            _ => Action::Message(
                "Cannot Run Program".into(),
                format!(
                    "{} is a Windows executable. There is no native version of {} in this build.",
                    self.command(),
                    self.name()
                ),
            ),
        }
    }

    // Use the original RC resources for a fresh icon instead of trusting
    // display driver-specific cache data or opening an executable by name.
    pub fn draw(self, c: &mut Canvas, x: i32, y: i32) {
        static SOL: crate::assets::Asset<icons::Icon> =
            crate::assets::Asset::new(|p| icons::decode(p.bytes("icons/sol.ico")));
        static WINMINE: crate::assets::Asset<icons::Icon> =
            crate::assets::Asset::new(|p| icons::decode(p.bytes("icons/winmine.ico")));
        match self {
            Self::Native(k) => icons::draw(c, x, y, k),
            Self::Solitaire => c.artwork(x, y, 32, 32, &*SOL),
            Self::Minesweeper => c.artwork(x, y, 32, 32, &*WINMINE),
        }
    }
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

// AddUpGroupFile intentionally ignores an odd final byte.
fn add_up_group_file(bytes: &[u8]) -> u16 {
    bytes.chunks_exact(2).fold(0u16, |sum, w| {
        sum.wrapping_add(u16::from_le_bytes([w[0], w[1]]))
    })
}

fn lock_group(bytes: &[u8]) -> Option<&[u8]> {
    if !(36..=65535).contains(&bytes.len())
        || !bytes.starts_with(b"PMCC")
        || add_up_group_file(bytes) != 0
    {
        return None;
    }
    // The built-in documents do not depend on optional extension tags.
    let segment = bytes.get(..word(bytes, 6)?)?;
    let count = word(segment, 32)?;
    (count <= 50 && 34 + count * 2 <= segment.len()).then_some(segment)
}

fn string(bytes: &[u8], field: usize) -> Option<&str> {
    let offset = word(bytes, field)?;
    if offset < 34 + word(bytes, 32)? * 2 {
        return None;
    }
    let tail = bytes.get(offset..)?;
    let text = std::str::from_utf8(&tail[..tail.iter().position(|&b| b == 0)?]).ok()?;
    (!text.trim().is_empty()
        && text.is_ascii()
        && !text.chars().any(char::is_control)
        && text.len() <= 128)
        .then_some(text)
}

fn load_item(bytes: &[u8], at: usize) -> Option<Shortcut> {
    if at < 34 + word(bytes, 32)? * 2 {
        return None;
    }
    let item = bytes.get(at..at + 24)?;
    let target = Target::parse(string(bytes, at + 20)?)?;
    let mut t = Shortcut::new(target);
    t.name = string(bytes, at + 18)?.into();
    t.x = i16::try_from(word(item, 0)?).ok()?.into();
    t.y = i16::try_from(word(item, 2)?).ok()?.into();
    Some(t)
}

fn create_item_icons(bytes: &[u8]) -> Option<Group> {
    let bytes = lock_group(bytes)?;
    let mut group = Group::new(string(bytes, 22)?);
    // CreateItemIcons walks backwards and LoadItem prepends each entry,
    // so the first occupied slot is the selected item. Zero means vacant.
    for i in (0..word(bytes, 32)?).rev() {
        let offset = word(bytes, 34 + i * 2)?;
        if offset != 0 {
            group.items.insert(0, load_item(bytes, offset)?);
        }
    }
    Some(group)
}

const GROUPS: [&str; 4] = [
    "groups/STARTUP.GRP",
    "groups/GAMES.GRP",
    "groups/ACCESSOR.GRP",
    "groups/MAIN.GRP",
];
pub(crate) fn valid(bytes: &[u8]) -> bool {
    create_item_icons(bytes).is_some()
}

pub(super) fn stock_groups() -> Vec<Group> {
    GROUPS
        .iter()
        .map(|name| create_item_icons(assets::current().bytes(name)).expect("checked GRP file"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_slot_order_and_empty_slots() {
        let g = stock_groups();
        assert_eq!(
            g.iter()
                .map(|g| (g.name.as_str(), g.items.len()))
                .collect::<Vec<_>>(),
            [
                ("StartUp", 0),
                ("Games", 2),
                ("Accessories", 13),
                ("Main", 8)
            ]
        );
        assert_eq!(g[1].items[0].name, "Solitaire");
        assert_eq!(g[1].items[1].name, "Minesweeper");
        assert_eq!(g[2].items[6].target, Target::Native(Kind::Calendar));
        assert_eq!((g[2].items[6].x, g[2].items[6].y), (21, 72));
        for t in g.iter().flat_map(|group| &group.items) {
            assert_eq!(t.name, t.target.name());
            assert_eq!(Target::parse(t.target.command()), Some(t.target));
        }
    }

    #[test]
    fn truncated_corrupt_or_unknown_segments_are_rejected() {
        assert_eq!(add_up_group_file(&[255, 255, 1, 0, 99]), 0);
        let bytes = assets::current().bytes(GROUPS[1]);
        for n in 0..bytes.len() {
            assert!(create_item_icons(&bytes[..n]).is_none());
        }
        let mut broken = bytes.to_vec();
        broken[207] ^= 1;
        assert!(create_item_icons(&broken).is_none());
        let item = word(bytes, 34).unwrap();
        let cmd = word(bytes, item + 20).unwrap();
        for (at, value) in [
            (0, 99),
            (6, 65535),
            (22, 0),
            (32, 255),
            (34, 65535),
            (item + 18, 65535),
            (item + 20, 0),
            (cmd, 97),
        ] {
            let mut broken = bytes.to_vec();
            broken[at..at + 2].copy_from_slice(&u16::to_le_bytes(value));
            broken[4..6].fill(0);
            let check = add_up_group_file(&broken).wrapping_neg();
            broken[4..6].copy_from_slice(&check.to_le_bytes());
            assert_eq!(add_up_group_file(&broken), 0);
            assert!(create_item_icons(&broken).is_none(), "offset {at}");
        }
    }
}
