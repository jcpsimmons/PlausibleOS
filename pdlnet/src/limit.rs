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
        self.check(key, false, Instant::now())
    }
    /// Count an event, or return false and count nothing.
    pub fn take(&self, key: &str) -> bool {
        self.check(key, true, Instant::now())
    }
    fn check(&self, key: &str, count: bool, now: Instant) -> bool {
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

/// How many times the limit of one address a whole IPv6 /48 gets.
pub const NETWORK: usize = 4;

/// Where a call comes from. One customer can hold 65,536 IPv6 /64s in a /48,
/// so limits count both.
#[derive(Clone, Debug)]
pub struct Origin {
    pub address: String,
    pub network: Option<String>,
}
impl Origin {
    pub fn new(ip: IpAddr) -> Self {
        let network = match ip.to_canonical() {
            IpAddr::V4(_) => None,
            IpAddr::V6(ip) => {
                let s = ip.segments();
                Some(format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2]))
            }
        };
        Self {
            address: address_key(ip),
            network,
        }
    }
}

/// A limit per address, with a higher one per network.
pub struct OriginLimiter {
    address: Limiter,
    network: Limiter,
}
impl OriginLimiter {
    pub fn new(rate: Rate) -> Self {
        Self {
            address: Limiter::new(rate),
            network: Limiter::new(Rate {
                count: rate.count.saturating_mul(NETWORK),
                ..rate
            }),
        }
    }
    pub fn take(&self, from: &Origin) -> bool {
        self.address.take(&from.address)
            && from.network.as_ref().is_none_or(|n| self.network.take(n))
    }
}

/// Calls in progress.
#[derive(Default)]
pub struct Lines {
    total: usize,
    address: HashMap<String, usize>,
    network: HashMap<String, usize>,
}
impl Lines {
    pub fn total(&self) -> usize {
        self.total
    }
    /// Count a call, or return false and count nothing.
    pub fn enter(&mut self, from: &Origin, all: usize, each: usize) -> bool {
        let held = |m: &HashMap<String, usize>, k: &str| m.get(k).copied().unwrap_or(0);
        let network = from.network.as_ref();
        if self.total >= all
            || held(&self.address, &from.address) >= each
            || network.is_some_and(|n| held(&self.network, n) >= each.saturating_mul(NETWORK))
        {
            return false;
        }
        self.total += 1;
        *self.address.entry(from.address.clone()).or_default() += 1;
        if let Some(n) = network {
            *self.network.entry(n.clone()).or_default() += 1
        }
        true
    }
    pub fn leave(&mut self, from: &Origin) {
        fn drop_one(m: &mut HashMap<String, usize>, k: &str) {
            if let Some(n) = m.get_mut(k) {
                *n -= 1;
                if *n == 0 {
                    m.remove(k);
                }
            }
        }
        self.total -= 1;
        drop_one(&mut self.address, &from.address);
        if let Some(n) = &from.network {
            drop_one(&mut self.network, n)
        }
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
            window: Duration::from_secs(60),
        });
        let start = Instant::now();
        let at = |key, count, s| l.check(key, count, start + Duration::from_secs(s));
        assert!(at("a", true, 0) && at("a", true, 10) && !at("a", true, 59));
        assert!(!at("a", false, 59) && at("b", false, 59));
        // The first event has left the window and the second has not.
        assert!(at("a", true, 61) && !at("a", true, 62));
    }
    #[test]
    fn rotating_through_a_48_hits_a_second_cap() {
        let from = |net: u16, sub: u16| {
            Origin::new(format!("2001:db8:{net:x}:{sub:x}::1").parse().unwrap())
        };
        let mut lines = Lines::default();
        let held = (0..64).filter(|&i| lines.enter(&from(1, i), 64, 4)).count();
        assert_eq!((held, lines.total()), (16, 16));
        assert!(lines.enter(&from(2, 0), 64, 4));
        lines.leave(&from(1, 0));
        assert!(lines.enter(&from(1, 99), 64, 4));
        // One /64 still has its own lower cap.
        let mut lines = Lines::default();
        assert_eq!(
            (0..9).filter(|_| lines.enter(&from(1, 1), 64, 4)).count(),
            4
        );

        let rate = OriginLimiter::new(Rate::new(3, 600));
        assert_eq!((0..1000).filter(|&i| rate.take(&from(1, i))).count(), 12);
        assert!(rate.take(&from(2, 0)));
        // IPv4 has no second cap.
        let v4 = |i: u8| Origin::new([10, 0, 0, i].into());
        assert_eq!((0..100).filter(|&i| rate.take(&v4(i))).count(), 100);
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
