//! What counts as the public internet, for a provider address somebody else typed (server-side request forgery).
//!
//! [`is_public_ip`] and [`is_public_host`] are plain checks a host can run when an address is saved. With the
//! `public-dns` feature, [`PublicDns`] applies the same rule to every address a name resolves to at connect time,
//! so a name that points inside, or changes its answer later, is refused too.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// IPv4 ranges that are never a public host: the IANA special-purpose registry, multicast, reserved and Azure's
/// platform address.
const PRIVATE_V4: [([u8; 4], u32); 16] = [
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10), // carrier-grade NAT, which holds a cloud metadata address
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16), // link-local, which holds the usual cloud metadata address
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 0, 2, 0], 24),
    ([192, 88, 99, 0], 24),
    ([192, 168, 0, 0], 16),
    ([198, 18, 0, 0], 15),
    ([198, 51, 100, 0], 24),
    ([203, 0, 113, 0], 24),
    ([224, 0, 0, 0], 4),
    ([240, 0, 0, 0], 4),
    ([168, 63, 129, 16], 32),
];

/// The parts of the IPv6 global unicast block `2000::/3` that are not a public host: IETF assignments (with
/// Teredo), 6to4 and the two documentation blocks.
const PRIVATE_V6: [([u16; 2], u32); 4] = [([0x2001, 0], 23), ([0x2001, 0x0db8], 32), ([0x2002, 0], 16), ([0x3fff, 0], 20)];

/// Domain endings that only ever name something private.
const PRIVATE_SUFFIXES: [&str; 4] = ["localhost", "internal", "local", "home.arpa"];

fn v4_in(ip: Ipv4Addr, net: [u8; 4], bits: u32) -> bool {
    u32::from(ip) >> (32 - bits) == u32::from_be_bytes(net) >> (32 - bits)
}

fn v6_in(ip: Ipv6Addr, net: [u16; 2], bits: u32) -> bool {
    let net = (u128::from(net[0]) << 112) | (u128::from(net[1]) << 96);
    u128::from(ip) >> (128 - bits) == net >> (128 - bits)
}

/// True when `ip` is a public address. IPv6 is public only inside `2000::/3`, which also leaves out loopback,
/// unique-local, link-local, NAT64 and every form that hides an IPv4 address.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !PRIVATE_V4.iter().any(|&(net, bits)| v4_in(v4, net, bits)),
        IpAddr::V6(v6) => v6_in(v6, [0x2000, 0], 3) && !PRIVATE_V6.iter().any(|&(net, bits)| v6_in(v6, net, bits)),
    }
}

/// True when `host`, as a URL parser prints it (IPv6 in brackets), can name a public server: a public address, or a
/// dotted name that is not under a private ending. A name can still resolve inside; [`PublicDns`] covers that.
pub fn is_public_host(host: &str) -> bool {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return is_public_ip(ip);
    }
    let name = bare.to_ascii_lowercase();
    name.contains('.')
        && !name.ends_with('.')
        && !PRIVATE_SUFFIXES.iter().any(|s| name == *s || name.strip_suffix(s).is_some_and(|rest| rest.ends_with('.')))
}

#[cfg(feature = "public-dns")]
pub use resolve::{refused_by_public_dns, PublicDns};

#[cfg(feature = "public-dns")]
mod resolve {
    use std::error::Error;
    use std::fmt;
    use std::net::SocketAddr;

    use reqwest::dns::{Addrs, Name, Resolve, Resolving};

    use super::is_public_ip;

    /// A name had an address that is not public.
    #[derive(Debug)]
    struct PrivateAddress;

    impl fmt::Display for PrivateAddress {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("the host resolves to an address that is not public")
        }
    }

    impl Error for PrivateAddress {}

    /// A [`reqwest`] resolver that refuses a name when any of its addresses is not public. A resolver is not asked
    /// about a literal address or behind a proxy, so also check the URL with [`super::is_public_host`] and turn
    /// proxies off.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct PublicDns;

    impl Resolve for PublicDns {
        fn resolve(&self, name: Name) -> Resolving {
            Box::pin(async move {
                let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
                if found.iter().any(|a| !is_public_ip(a.ip())) {
                    return Err(PrivateAddress.into());
                }
                Ok(Box::new(found.into_iter()) as Addrs)
            })
        }
    }

    /// True when a request failed because [`PublicDns`] refused the name, so nothing was sent.
    pub fn refused_by_public_dns(error: &reqwest::Error) -> bool {
        let mut source = error.source();
        while let Some(cause) = source {
            if cause.is::<PrivateAddress>() {
                return true;
            }
            source = cause.source();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn private_and_special_addresses_are_not_public() {
        for text in [
            "0.0.0.0",
            "10.1.2.3",
            "100.100.100.200",
            "127.0.0.1",
            "169.254.169.254",
            "172.31.255.255",
            "192.168.0.1",
            "198.19.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "168.63.129.16",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:8.8.8.8",
            "64:ff9b::7f00:1",
            "fd00:ec2::254",
            "fe80::1",
            "2001:db8::1",
            "2002:7f00:1::",
        ] {
            assert!(!is_public_ip(ip(text)), "{text}");
        }
        for text in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700::1111", "2001:4860:4860::8888"] {
            assert!(is_public_ip(ip(text)), "{text}");
        }
    }

    #[test]
    fn private_names_are_not_public_hosts() {
        for host in ["localhost", "metadata", "metadata.google.internal", "a.local", "x.home.arpa", "api.example.com.", "[::1]", "10.0.0.1"]
        {
            assert!(!is_public_host(host), "{host}");
        }
        for host in ["api.openai.com", "example.internalcorp.com", "[2606:4700::1111]", "8.8.8.8"] {
            assert!(is_public_host(host), "{host}");
        }
    }

    #[cfg(feature = "public-dns")]
    #[tokio::test]
    async fn a_name_that_resolves_inside_is_refused_before_anything_is_sent() {
        let client = reqwest::Client::builder().no_proxy().dns_resolver(std::sync::Arc::new(PublicDns)).build().unwrap();
        let error = client.get("http://localhost:9/").send().await.unwrap_err();
        assert!(refused_by_public_dns(&error), "{error:?}");
    }
}
