//! What Phone Number accepts, and whether that call must be encrypted.
use std::net::IpAddr;

const PLAIN_PORT: u16 = 23;
const TLS_PORT: u16 = 992;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

/// Loopback, private, link-local and unique local addresses.
pub(super) fn nearby(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => nearby(v4.into()),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}

impl Address {
    /// `host`, `host:port` or `[ipv6]:port`. TLS is chosen from the name as
    /// typed, never from what DNS returns, so a forged answer cannot turn
    /// encryption off. A `tls://` prefix asks for TLS on a local address.
    pub fn parse(text: &str) -> Result<Self, String> {
        const BAD: &str = "Enter a host name and port, such as localhost:2323.";
        let text = text.trim();
        let (forced, rest) = match text.strip_prefix("tls://") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (host, tail) = v6.split_once(']').ok_or(BAD)?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| BAD)?;
            match tail {
                "" => (host, None),
                _ => (host, Some(tail.strip_prefix(':').ok_or(BAD)?)),
            }
        } else if rest.parse::<std::net::Ipv6Addr>().is_ok() {
            (rest, None)
        } else {
            match rest.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (rest, None),
            }
        };
        let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
        if host.is_empty()
            || host.len() > 253
            || !host.chars().all(valid)
            || host.starts_with(['-', '.'])
        {
            return Err(BAD.into());
        }
        let host = host.to_ascii_lowercase();
        let local = match host.parse::<IpAddr>() {
            Ok(ip) => nearby(ip),
            Err(_) => !host.contains('.') || host.ends_with(".local"),
        };
        let tls = forced || !local;
        let port = match port {
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
                p.parse().ok().filter(|p| *p != 0).ok_or(BAD)?
            }
            Some(_) => return Err(BAD.into()),
            None if tls => TLS_PORT,
            None => PLAIN_PORT,
        };
        Ok(Self { host, port, tls })
    }
}
