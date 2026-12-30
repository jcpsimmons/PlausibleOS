//! Source ports from WIN31/APPS. USER supplies client coordinates and the
//! clipboard. GDI supplies the VGA strikes. KERNEL supplies document storage.
//! The host wall clock replaces DOS GETTIME and GETDATE interrupts.
#[cfg(test)]
use crate::gdi::{Canvas, Rect};
use std::cell::Cell;
use time::OffsetDateTime;

mod calendar;
mod charmap;
mod clock;
mod line;
#[cfg(test)]
mod workflows;
pub use calendar::Calendar;
pub use charmap::Charmap;
pub use clock::Clock;

thread_local! {
    static REPLAY_TIME: Cell<Option<OffsetDateTime>> = const { Cell::new(None) };
}

/// Replay Clock and Calendar input at a captured wall time on this thread.
/// Enter before creating the window so GETDATE during initialization and
/// GETTIME during later paints see the same instant. USER ticks still advance.
pub fn with_wall_time<T>(instant: OffsetDateTime, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<OffsetDateTime>);
    impl Drop for Restore {
        fn drop(&mut self) {
            REPLAY_TIME.set(self.0);
        }
    }
    let _restore = Restore(REPLAY_TIME.replace(Some(instant)));
    run()
}

fn local_time() -> OffsetDateTime {
    REPLAY_TIME.get().unwrap_or_else(crate::platform::now)
}

#[test]
fn replay_time_is_scoped_and_restores_the_live_clock() {
    let initial = OffsetDateTime::UNIX_EPOCH;
    let before = OffsetDateTime::now_utc();
    with_wall_time(initial, || {
        let later = initial + time::Duration::hours(1);
        assert_eq!(with_wall_time(later, local_time), later);
        assert_eq!(local_time(), initial);
        assert!(
            std::panic::catch_unwind(|| with_wall_time(later, || panic!("abort replay"))).is_err()
        );
        assert_eq!(local_time(), initial);
        assert!(std::thread::spawn(local_time).join().unwrap() >= before);
    });
    let restored = local_time();
    assert!((before..=OffsetDateTime::now_utc()).contains(&restored));
    assert!(REPLAY_TIME.get().is_none());
}

// FNV-1a over row-major RGB. These values come from the corresponding
// client rectangles of the VGA 640x480 captures of the source-built apps.
// Each test sets the observed wall time and, if inside, the pointer.
#[cfg(test)]
fn compare_reference(c: &Canvas, r: Rect, name: &str) {
    let expected = match name {
        "clock" => 0xe909_3a6f_a848_ffd3,
        "clocka" => 0xce24_b919_2365_579d,
        "clockfont_clean" => 0xee41_93ba_0c8f_d012,
        "char" => 0xa151_a7b5_b95e_a356,
        "cal" => 0xe656_274e_16f5_07ff,
        "calm" => 0x1ae3_dd81_dd15_bd55,
        "calsave" => 0xb683_da28_e29c_6324,
        "calshow_clean" => 0x71d1_c0e5_5d22_b290,
        "calmark_clean" => 0x34ba_416d_c176_6dc5,
        "calspecial_clean" => 0xb027_fcbd_ea01_ba86,
        "calalarm_clean" => 0xf0bf_0efb_bf46_dda2,
        "calremove_clean" => 0xa994_132a_26a7_5897,
        "calday_clean" => 0x09bb_8bd4_4961_0583,
        _ => panic!("Unknown accessory capture {name}"),
    };
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let [_, red, green, blue] = c.get_pixel(x, y).unwrap().to_be_bytes();
            for byte in [red, green, blue] {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    assert_eq!(hash, expected, "VGA client differs from {name}.png");
}
