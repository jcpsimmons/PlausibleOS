//! Sliding window rate limits. Memory is bounded per limit.
use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

const MAX_KEYS: usize = 20_000;

/// At most `count` events in each `window`.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub count: usize,
    pub window: Duration,
}
impl Rate {
    pub const fn new(count: usize, seconds: u64) -> Self {
        Self {
            count,
            window: Duration::from_secs(seconds),
        }
    }
}

pub struct Limiter {
    rate: Rate,
    seen: Mutex<HashMap<String, VecDeque<Instant>>>,
}
impl Limiter {
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            seen: Mutex::default(),
        }
    }
    /// True while the key is under its limit. Does not count an event.
    pub fn open(&self, key: &str) -> bool {
        self.check(key, false)
    }
    /// Count an event, or return false and count nothing.
    pub fn take(&self, key: &str) -> bool {
        self.check(key, true)
    }
    fn check(&self, key: &str, count: bool) -> bool {
        let now = Instant::now();
        let mut seen = self.seen.lock().unwrap();
        let live = |t: &Instant| now.duration_since(*t) < self.rate.window;
        if count && seen.len() >= MAX_KEYS && !seen.contains_key(key) {
            seen.retain(|_, v| v.back().is_some_and(live));
            if seen.len() >= MAX_KEYS {
                // Under a flood of addresses, forget the quietest half.
                let mut last: Vec<_> = seen.values().filter_map(|v| v.back().copied()).collect();
                let middle = last.len() / 2;
                let (_, &mut cut, _) = last.select_nth_unstable(middle);
                seen.retain(|_, v| v.back().is_some_and(|t| *t > cut));
            }
        }
        let Some(times) = seen.get_mut(key) else {
            if count && self.rate.count > 0 {
                seen.insert(key.to_owned(), VecDeque::from([now]));
            }
            return self.rate.count > 0;
        };
        while times.front().is_some_and(|t| !live(t)) {
            times.pop_front();
        }
        if times.len() >= self.rate.count {
            return false;
        }
        if count {
            times.push_back(now)
        }
        true
    }
}

/// One caller's address. IPv6 customers hold a whole /64, so count that.
pub fn address_key(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => ip.to_string(),
            None => {
                let s = ip.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_slides_and_keys_are_separate() {
        let l = Limiter::new(Rate {
            count: 2,
            window: Duration::from_millis(60),
        });
        assert!(l.take("a") && l.take("a") && !l.take("a"));
        assert!(!l.open("a") && l.open("b"));
        std::thread::sleep(Duration::from_millis(70));
        assert!(l.take("a"));
    }
    #[test]
    fn many_addresses_stay_bounded() {
        let l = Limiter::new(Rate::new(1, 600));
        for i in 0..MAX_KEYS + 500 {
            l.take(&i.to_string());
        }
        assert!(l.seen.lock().unwrap().len() <= MAX_KEYS);
        let k = |s: &str| address_key(s.parse().unwrap());
        assert_eq!(k("::ffff:10.0.0.1"), "10.0.0.1");
        assert_eq!(k("2001:db8:1:2:3::4"), k("2001:db8:1:2:9::9"));
    }
}
