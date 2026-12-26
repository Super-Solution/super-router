//! An optional request limit per client address, applied before the API key is checked so that a flood never
//! reaches authentication or storage. [`limited`] wraps the router [`crate::handler`] returns.
//!
//! The counts live in the process: with N instances a client gets up to N times the limit. `GET /healthz` is never
//! counted.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use super_router_contracts::RouterError;

use crate::http::{error_response, ApiError};

/// The most client addresses remembered at once. When all of them are still inside their window, a new address is
/// refused until one clears.
const MAX_CLIENTS: usize = 100_000;

/// The client's address behind `trusted_hops` proxies of your own.
///
/// `X-Forwarded-For` is written by whoever sends the request, so only the entries your proxies appended count: the
/// client is the entry `trusted_hops` from the right (1 for one reverse proxy, 2 for a load balancer that appends
/// the client and itself). With 0, or a header too short or not an address there, it is the connection's `peer`.
pub fn client_address(headers: &HeaderMap, peer: IpAddr, trusted_hops: usize) -> IpAddr {
    if trusted_hops > 0 {
        // Lossy on purpose: dropping an unreadable value would shift the positions counted from the right.
        let values: Vec<_> = headers.get_all("x-forwarded-for").iter().map(|v| String::from_utf8_lossy(v.as_bytes())).collect();
        let entries: Vec<&str> = values.iter().flat_map(|v| v.split(',')).map(str::trim).collect();
        let entry = entries.len().checked_sub(trusted_hops).and_then(|i| entries[i].parse::<IpAddr>().ok());
        if let Some(ip) = entry {
            return ip.to_canonical();
        }
    }
    peer.to_canonical()
}

/// IPv6 clients are counted per /64, so moving inside one prefix does not start a new count.
fn bucket(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64))),
    }
}

/// How many requests one client may make.
#[derive(Debug)]
pub struct RateLimit {
    /// Time one request costs.
    interval: Duration,
    burst: u32,
    trusted_hops: usize,
    max_clients: usize,
    /// Per bucket, when its count is clear again.
    clear_at: Mutex<HashMap<IpAddr, Instant>>,
}

impl RateLimit {
    /// `requests` a minute, all of which may come at once ([`RateLimit::burst`] changes that).
    pub fn per_minute(requests: NonZeroU32) -> Self {
        Self {
            interval: Duration::from_secs(60) / requests.get(),
            burst: requests.get(),
            trusted_hops: 0,
            max_clients: MAX_CLIENTS,
            clear_at: Mutex::new(HashMap::new()),
        }
    }

    /// How many requests may come at once.
    #[must_use]
    pub fn burst(mut self, requests: NonZeroU32) -> Self {
        self.burst = requests.get();
        self
    }

    /// How many proxies of your own stand in front; see [`client_address`].
    #[must_use]
    pub fn trusted_hops(mut self, hops: usize) -> Self {
        self.trusted_hops = hops;
        self
    }

    /// Counts one request, or says how long to wait.
    fn take(&self, client: IpAddr, now: Instant) -> Result<(), Duration> {
        let key = bucket(client);
        let mut clear_at = self.clear_at.lock().unwrap_or_else(PoisonError::into_inner);
        if clear_at.len() >= self.max_clients && !clear_at.contains_key(&key) {
            clear_at.retain(|_, at| *at > now);
            if clear_at.len() >= self.max_clients {
                return Err(self.interval);
            }
        }
        let at = clear_at.get(&key).copied().filter(|at| *at > now).unwrap_or(now);
        let allowed = self.interval * (self.burst - 1);
        let ahead = at - now;
        if ahead > allowed {
            return Err(ahead - allowed);
        }
        clear_at.insert(key, at + self.interval);
        Ok(())
    }
}

/// Puts `limit` in front of `app`. A refused request gets `429 rate_limited` with `Retry-After` in seconds.
///
/// The peer address comes from axum's [`ConnectInfo`], so serve with
/// `into_make_service_with_connect_info::<SocketAddr>()`. Without it every client that no trusted proxy names
/// shares one count.
pub fn limited(app: axum::Router, limit: RateLimit) -> axum::Router {
    app.layer(from_fn_with_state(Arc::new(limit), check))
}

async fn check(State(limit): State<Arc<RateLimit>>, req: Request, next: Next) -> Response {
    if req.method() == Method::GET && req.uri().path() == "/healthz" {
        return next.run(req).await;
    }
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map_or(IpAddr::V6(Ipv6Addr::UNSPECIFIED), |c| c.0.ip());
    let client = client_address(req.headers(), peer, limit.trusted_hops);
    match limit.take(client, Instant::now()) {
        Ok(()) => next.run(req).await,
        Err(wait) => {
            let mut error = RouterError::new("rate_limited", 429);
            error.retryable = true;
            let mut res = error_response(&ApiError::from(error));
            let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
            res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            res
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn forwarded(value: &[u8]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_bytes(value).unwrap());
        headers
    }

    fn n(value: u32) -> NonZeroU32 {
        NonZeroU32::new(value).unwrap()
    }

    #[test]
    fn only_the_entries_your_proxies_wrote_are_read() {
        let peer = ip("10.0.0.5");
        let spoofed = forwarded(b"9.9.9.9, 203.0.113.7, 130.211.0.1");
        assert_eq!(client_address(&spoofed, peer, 0), peer);
        assert_eq!(client_address(&spoofed, peer, 1), ip("130.211.0.1"));
        assert_eq!(client_address(&spoofed, peer, 2), ip("203.0.113.7"));
        assert_eq!(client_address(&forwarded(b"203.0.113.7"), peer, 2), peer);
        assert_eq!(client_address(&forwarded(b"nope"), peer, 1), peer);
        assert_eq!(client_address(&forwarded(b"\xff, 203.0.113.7, 130.211.0.1"), peer, 2), ip("203.0.113.7"));
        assert_eq!(client_address(&HeaderMap::new(), ip("::ffff:203.0.113.9"), 0), ip("203.0.113.9"));
    }

    #[test]
    fn the_burst_is_spent_and_comes_back_one_request_at_a_time() {
        let limit = RateLimit::per_minute(n(30)).burst(n(2));
        let (start, a) = (Instant::now(), ip("203.0.113.1"));
        assert!(limit.take(a, start).is_ok());
        assert!(limit.take(a, start).is_ok());
        assert_eq!(limit.take(a, start), Err(Duration::from_secs(2)));
        assert!(limit.take(ip("203.0.113.2"), start).is_ok());
        assert!(limit.take(a, start + Duration::from_secs(2)).is_ok());
        assert!(limit.take(a, start + Duration::from_secs(2)).is_err());
    }

    #[test]
    fn one_ipv6_prefix_is_one_client() {
        let limit = RateLimit::per_minute(n(1));
        let now = Instant::now();
        assert!(limit.take(ip("2001:db8:1:2:aaaa::1"), now).is_ok());
        assert!(limit.take(ip("2001:db8:1:2:bbbb::9"), now).is_err());
        assert!(limit.take(ip("2001:db8:1:3::1"), now).is_ok());
    }

    #[test]
    fn a_full_table_refuses_new_clients_until_one_clears() {
        let mut limit = RateLimit::per_minute(n(1));
        limit.max_clients = 2;
        let now = Instant::now();
        assert!(limit.take(ip("203.0.113.1"), now).is_ok());
        assert!(limit.take(ip("203.0.113.2"), now).is_ok());
        assert!(limit.take(ip("203.0.113.3"), now).is_err());
        assert!(limit.take(ip("203.0.113.3"), now + Duration::from_secs(61)).is_ok());
    }
}
