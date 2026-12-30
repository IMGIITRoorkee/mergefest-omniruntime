//! Outbound HTTP requests guarded by origin allowlists, SSRF protection, and run limits.

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use omnirt_manifest::Origin;
use ureq::Agent;
use ureq::config::Config;
use ureq::http::{self, HeaderName, HeaderValue, Method, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::Url;

use crate::status;

/// Maximum number of HTTP requests an app may make in a single run.
pub const MAX_REQUESTS_PER_RUN: usize = 20;
/// Maximum number of redirects followed for a single request.
pub const MAX_REDIRECTS: usize = 5;
/// Maximum length of a request or redirect URL, in bytes.
pub const MAX_URL_BYTES: usize = 8 * 1024;
/// Maximum total size of request headers, in bytes.
pub const MAX_REQUEST_HEADERS_BYTES: usize = 16 * 1024;
/// Maximum number of request headers.
pub const MAX_REQUEST_HEADERS_COUNT: usize = 64;
/// Maximum total size of buffered response headers, in bytes.
pub const MAX_RESPONSE_HEADERS_BYTES: usize = 16 * 1024;
/// Maximum size of a request body, in bytes.
pub const MAX_REQUEST_BODY_BYTES: usize = 64 * 1024;
/// Maximum size of a response body, in bytes.
pub const MAX_RESPONSE_BODY_BYTES: usize = 1024 * 1024;

/// Which origins an app may contact during a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkPolicy {
    allowed_origins: BTreeSet<Origin>,
    allow_local_network: bool,
}

impl NetworkPolicy {
    /// Effective allowlist is the exact intersection of what the app requested in
    /// `app.toml` and what the runner allowed with `--allow-origin`.
    pub fn new(
        requested: &BTreeSet<Origin>,
        allowed: &BTreeSet<Origin>,
        allow_local_network: bool,
    ) -> Self {
        Self {
            allowed_origins: requested.intersection(allowed).cloned().collect(),
            allow_local_network,
        }
    }

    /// Whether `origin` is permitted under this policy.
    pub fn allows(&self, origin: &Origin) -> bool {
        if !self.allowed_origins.contains(origin) {
            return false;
        }
        if !origin.is_https() {
            return self.allow_local_network && origin.is_loopback_host();
        }
        true
    }

    /// Whether loopback connections and loopback `http://` are enabled.
    pub fn allows_local_network(&self) -> bool {
        self.allow_local_network
    }

    /// The effective intersected origins.
    pub fn allowed_origins(&self) -> &BTreeSet<Origin> {
        &self.allowed_origins
    }
}

/// The buffered response from the most recent successful HTTP request.
#[derive(Clone, Debug, Default)]
pub(crate) struct BufferedResponse {
    pub(crate) headers: Vec<u8>,
    pub(crate) body: Vec<u8>,
}

/// Per-run HTTP state held inside [`crate::HostState`].
#[derive(Debug, Default)]
pub(crate) struct NetworkState {
    policy: NetworkPolicy,
    deadline: Option<Instant>,
    requests_made: usize,
    pub(crate) last_response: Option<BufferedResponse>,
}

impl NetworkState {
    pub(crate) fn new(policy: NetworkPolicy, deadline: Option<Instant>) -> Self {
        Self {
            policy,
            deadline,
            requests_made: 0,
            last_response: None,
        }
    }

    pub(crate) fn send_request(
        &mut self,
        method_bytes: &[u8],
        url_bytes: &[u8],
        headers_bytes: &[u8],
        body_bytes: &[u8],
    ) -> i32 {
        self.last_response = None;

        if self.requests_made >= MAX_REQUESTS_PER_RUN {
            return status::ERR_TOO_MANY_REQUESTS;
        }
        self.requests_made += 1;

        let Ok(method_str) = std::str::from_utf8(method_bytes) else {
            return status::ERR_INVALID_REQUEST;
        };
        let Ok(mut current_method) = parse_method(method_str) else {
            return status::ERR_INVALID_REQUEST;
        };

        if url_bytes.is_empty() || url_bytes.len() > MAX_URL_BYTES {
            return status::ERR_INVALID_REQUEST;
        }
        let Ok(url_str) = std::str::from_utf8(url_bytes) else {
            return status::ERR_INVALID_REQUEST;
        };
        let Ok(mut current_url) = Url::parse(url_str) else {
            return status::ERR_INVALID_REQUEST;
        };
        if current_url.scheme() != "http" && current_url.scheme() != "https" {
            return status::ERR_ORIGIN_DENIED;
        }
        let Ok(mut current_origin) = Origin::from_url(&current_url) else {
            return status::ERR_INVALID_REQUEST;
        };

        if headers_bytes.len() > MAX_REQUEST_HEADERS_BYTES {
            return status::ERR_INVALID_REQUEST;
        }
        let Ok(mut current_headers) = parse_request_headers(headers_bytes) else {
            return status::ERR_INVALID_REQUEST;
        };

        if body_bytes.len() > MAX_REQUEST_BODY_BYTES {
            return status::ERR_INVALID_REQUEST;
        }
        let mut current_body = body_bytes.to_vec();

        if !self.policy.allows(&current_origin) {
            return status::ERR_ORIGIN_DENIED;
        }

        for redirect_count in 0..=MAX_REDIRECTS {
            let timeout = match self.deadline {
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return status::ERR_TIMEOUT;
                    }
                    Some(remaining)
                }
                None => None,
            };

            let blocked_ip = Arc::new(AtomicBool::new(false));
            let resolver = PinnedResolver {
                allow_local_network: self.policy.allow_local_network,
                blocked: blocked_ip.clone(),
            };

            let config = Config::builder()
                .max_redirects(0)
                .http_status_as_error(false)
                .proxy(None)
                .https_only(!self.policy.allow_local_network)
                .timeout_global(timeout)
                .build();
            let agent = Agent::with_parts(config, DefaultConnector::default(), resolver);

            let mut builder = http::Request::builder()
                .method(current_method.clone())
                .uri(current_url.as_str());
            for (name, value) in &current_headers {
                builder = builder.header(name, value);
            }
            let Ok(request) = builder.body(current_body.as_slice()) else {
                return status::ERR_INVALID_REQUEST;
            };

            let mut response = match agent.run(request) {
                Ok(resp) => resp,
                Err(err) => {
                    if blocked_ip.load(Ordering::SeqCst) {
                        return status::ERR_ORIGIN_DENIED;
                    }
                    if matches!(err, ureq::Error::Timeout(_))
                        || self.deadline.is_some_and(|d| Instant::now() >= d)
                    {
                        return status::ERR_TIMEOUT;
                    }
                    return status::ERR_NETWORK;
                }
            };

            let code = response.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308)
                && let Some(location) = response.headers().get(http::header::LOCATION)
            {
                if redirect_count == MAX_REDIRECTS {
                    return status::ERR_TOO_MANY_REDIRECTS;
                }
                let Ok(loc_str) = location.to_str() else {
                    return status::ERR_INVALID_REQUEST;
                };
                let Ok(next_url) = current_url.join(loc_str) else {
                    return status::ERR_INVALID_REQUEST;
                };
                if next_url.as_str().len() > MAX_URL_BYTES {
                    return status::ERR_INVALID_REQUEST;
                }
                if next_url.scheme() != "http" && next_url.scheme() != "https" {
                    return status::ERR_ORIGIN_DENIED;
                }
                let Ok(next_origin) = Origin::from_url(&next_url) else {
                    return status::ERR_INVALID_REQUEST;
                };
                if !self.policy.allows(&next_origin) {
                    return status::ERR_ORIGIN_DENIED;
                }
                if next_origin != current_origin {
                    current_headers.retain(|(name, _)| name != http::header::AUTHORIZATION);
                }
                if code == 303 || ((code == 301 || code == 302) && current_method == Method::POST) {
                    current_method = Method::GET;
                    current_body.clear();
                    current_headers.retain(|(name, _)| name != http::header::CONTENT_TYPE);
                }
                current_url = next_url;
                current_origin = next_origin;
                continue;
            }

            let mut headers_out = Vec::new();
            for (name, value) in response.headers() {
                let Ok(val_str) = value.to_str() else {
                    continue;
                };
                let line_len = name.as_str().len() + 2 + val_str.len() + 1;
                if headers_out.len() + line_len > MAX_RESPONSE_HEADERS_BYTES {
                    return status::ERR_RESPONSE_TOO_LARGE;
                }
                headers_out.extend_from_slice(name.as_str().as_bytes());
                headers_out.extend_from_slice(b": ");
                headers_out.extend_from_slice(val_str.as_bytes());
                headers_out.push(b'\n');
            }

            let mut body_out = Vec::new();
            let mut reader = response
                .body_mut()
                .as_reader()
                .take((MAX_RESPONSE_BODY_BYTES + 1) as u64);
            if let Err(err) = reader.read_to_end(&mut body_out) {
                if err.kind() == io::ErrorKind::TimedOut
                    || self.deadline.is_some_and(|d| Instant::now() >= d)
                {
                    return status::ERR_TIMEOUT;
                }
                return status::ERR_NETWORK;
            }
            if body_out.len() > MAX_RESPONSE_BODY_BYTES {
                return status::ERR_RESPONSE_TOO_LARGE;
            }

            self.last_response = Some(BufferedResponse {
                headers: headers_out,
                body: body_out,
            });
            return i32::from(code);
        }

        status::ERR_TOO_MANY_REDIRECTS
    }
}

fn parse_method(s: &str) -> Result<Method, ()> {
    match s {
        "GET" => Ok(Method::GET),
        "POST" => Ok(Method::POST),
        "PUT" => Ok(Method::PUT),
        "PATCH" => Ok(Method::PATCH),
        "DELETE" => Ok(Method::DELETE),
        "HEAD" => Ok(Method::HEAD),
        _ => Err(()),
    }
}

/// Returns `true` if `name` (lowercase) is a hop-by-hop or host header that apps may not set.
pub fn is_forbidden_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "keep-alive"
            | "upgrade"
            | "te"
    ) || lower.starts_with("proxy-")
}

fn parse_request_headers(raw: &[u8]) -> Result<Vec<(HeaderName, HeaderValue)>, ()> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let text = std::str::from_utf8(raw).map_err(|_| ())?;
    if text.contains('\r') {
        return Err(());
    }
    let mut headers = Vec::new();
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        if headers.len() >= MAX_REQUEST_HEADERS_COUNT {
            return Err(());
        }
        let (raw_name, raw_value) = line.split_once(':').ok_or(())?;
        let name_str = raw_name.trim();
        if name_str.is_empty() || name_str != raw_name || is_forbidden_header(name_str) {
            return Err(());
        }
        let val_str = raw_value.trim();
        let name = HeaderName::from_bytes(name_str.as_bytes()).map_err(|_| ())?;
        let value = HeaderValue::from_str(val_str).map_err(|_| ())?;
        headers.push((name, value));
    }
    Ok(headers)
}

/// DNS resolver that resolves once, validates every returned IP against SSRF rules, and
/// returns only validated socket addresses so the connection is pinned to them.
#[derive(Debug)]
struct PinnedResolver {
    allow_local_network: bool,
    blocked: Arc<AtomicBool>,
}

impl Resolver for PinnedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = DefaultResolver::default().resolve(uri, config, timeout)?;
        if addrs.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        for addr in addrs.iter() {
            if is_ip_blocked(addr.ip(), self.allow_local_network) {
                self.blocked.store(true, Ordering::SeqCst);
                return Err(ureq::Error::Io(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "resolved IP address is blocked by network policy",
                )));
            }
        }
        Ok(addrs)
    }
}

/// Returns `true` if `ip` is in a blocked range (private, loopback, link-local,
/// unspecified, multicast, documentation, CGNAT, NAT64, IPv4-mapped blocked IPv4, etc.).
///
/// When `allow_local_network` is `true`, loopback addresses (`127.0.0.0/8` and `::1`)
/// are permitted, while all other private/link-local/reserved ranges remain blocked.
pub fn is_ip_blocked(ip: IpAddr, allow_local_network: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => is_ipv4_blocked(v4, allow_local_network),
        IpAddr::V6(v6) => is_ipv6_blocked(v6, allow_local_network),
    }
}

fn is_ipv4_blocked(v4: Ipv4Addr, allow_local_network: bool) -> bool {
    let o = v4.octets();
    // 127.0.0.0/8 loopback
    if o[0] == 127 {
        return !allow_local_network;
    }
    // 0.0.0.0/8 unspecified ("this network")
    if o[0] == 0 {
        return true;
    }
    // 10.0.0.0/8 private
    if o[0] == 10 {
        return true;
    }
    // 100.64.0.0/10 CGNAT
    if o[0] == 100 && (o[1] & 0xc0) == 64 {
        return true;
    }
    // 169.254.0.0/16 link-local / cloud metadata
    if o[0] == 169 && o[1] == 254 {
        return true;
    }
    // 172.16.0.0/12 private
    if o[0] == 172 && (o[1] & 0xf0) == 16 {
        return true;
    }
    // 192.0.0.0/24 IETF protocol assignments
    if o[0] == 192 && o[1] == 0 && o[2] == 0 {
        return true;
    }
    // 192.0.2.0/24 TEST-NET-1
    if o[0] == 192 && o[1] == 0 && o[2] == 2 {
        return true;
    }
    // 192.168.0.0/16 private
    if o[0] == 192 && o[1] == 168 {
        return true;
    }
    // 198.18.0.0/15 benchmarking
    if o[0] == 198 && (o[1] & 0xfe) == 18 {
        return true;
    }
    // 198.51.100.0/24 TEST-NET-2
    if o[0] == 198 && o[1] == 51 && o[2] == 100 {
        return true;
    }
    // 203.0.113.0/24 TEST-NET-3
    if o[0] == 203 && o[1] == 0 && o[2] == 113 {
        return true;
    }
    // 224.0.0.0/4 multicast and 240.0.0.0/4 reserved / broadcast
    if o[0] >= 224 {
        return true;
    }
    false
}

fn is_ipv6_blocked(v6: Ipv6Addr, allow_local_network: bool) -> bool {
    // ::1/128 loopback
    if v6.is_loopback() {
        return !allow_local_network;
    }
    // ::/128 unspecified
    if v6.is_unspecified() {
        return true;
    }
    // ::ffff:0:0/96 IPv4-mapped IPv6 -> unwrap and apply IPv4 rules
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_ipv4_blocked(v4, allow_local_network);
    }
    let s = v6.segments();
    // 64:ff9b::/96 well-known NAT64 prefix -> check embedded IPv4
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        let embedded = Ipv4Addr::new(
            (s[6] >> 8) as u8,
            (s[6] & 0xff) as u8,
            (s[7] >> 8) as u8,
            (s[7] & 0xff) as u8,
        );
        return is_ipv4_blocked(embedded, allow_local_network);
    }
    // 64:ff9b:1::/48 local-use NAT64 prefix (RFC 8215)
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0x0001 {
        return true;
    }
    // 100::/64 discard-only
    if s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0 {
        return true;
    }
    // 2001:db8::/32 documentation
    if s[0] == 0x2001 && s[1] == 0x0db8 {
        return true;
    }
    // fc00::/7 unique local addresses (ULA)
    if (s[0] & 0xfe00) == 0xfc00 {
        return true;
    }
    // fe80::/10 link-local
    if (s[0] & 0xffc0) == 0xfe80 {
        return true;
    }
    // ff00::/8 multicast
    if (s[0] & 0xff00) == 0xff00 {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_all_private_and_reserved_ipv4_ranges() {
        let always_blocked = [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.254",
            "100.64.0.1",
            "100.127.255.254",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.0.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
        ];
        for addr in always_blocked {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(is_ip_blocked(ip, false), "{addr} should be blocked");
            assert!(
                is_ip_blocked(ip, true),
                "{addr} should remain blocked even with allow_local_network"
            );
        }

        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        assert!(is_ip_blocked(loopback, false));
        assert!(!is_ip_blocked(loopback, true));

        let public_ips = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "100.63.255.255",
            "172.32.0.1",
        ];
        for addr in public_ips {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(!is_ip_blocked(ip, false), "{addr} should be allowed");
        }
    }

    #[test]
    fn blocks_all_private_and_reserved_ipv6_ranges() {
        let always_blocked = [
            "::",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:192.168.1.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b::169.254.169.254",
            "64:ff9b:1::1",
            "100::1",
            "2001:db8::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
        ];
        for addr in always_blocked {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(is_ip_blocked(ip, false), "{addr} should be blocked");
            assert!(
                is_ip_blocked(ip, true),
                "{addr} should remain blocked even with allow_local_network"
            );
        }

        let loopback_v6: IpAddr = "::1".parse().unwrap();
        assert!(is_ip_blocked(loopback_v6, false));
        assert!(!is_ip_blocked(loopback_v6, true));

        let mapped_loopback: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        assert!(is_ip_blocked(mapped_loopback, false));
        assert!(!is_ip_blocked(mapped_loopback, true));

        let public_v6 = [
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "64:ff9b::93.184.216.34",
        ];
        for addr in public_v6 {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(!is_ip_blocked(ip, false), "{addr} should be allowed");
        }
    }

    #[test]
    fn policy_intersects_origins_and_enforces_https_only_by_default() {
        let https_a: Origin = "https://a.example.com".parse().unwrap();
        let https_b: Origin = "https://b.example.com".parse().unwrap();
        let http_local: Origin = "http://127.0.0.1:8080".parse().unwrap();
        let http_remote: Origin = "http://a.example.com".parse().unwrap();

        let requested = BTreeSet::from([
            https_a.clone(),
            https_b.clone(),
            http_local.clone(),
            http_remote.clone(),
        ]);
        let allowed = BTreeSet::from([https_a.clone(), http_local.clone(), http_remote.clone()]);

        let strict = NetworkPolicy::new(&requested, &allowed, false);
        assert!(strict.allows(&https_a));
        assert!(!strict.allows(&https_b));
        assert!(!strict.allows(&http_local));
        assert!(!strict.allows(&http_remote));

        let local = NetworkPolicy::new(&requested, &allowed, true);
        assert!(local.allows(&https_a));
        assert!(local.allows(&http_local));
        assert!(!local.allows(&http_remote));
    }

    #[test]
    fn rejects_forbidden_and_malformed_headers() {
        for bad in [
            "Host: evil.example.com",
            "host: evil.example.com",
            "Content-Length: 5",
            "Transfer-Encoding: chunked",
            "Connection: keep-alive",
            "Keep-Alive: timeout=5",
            "Upgrade: websocket",
            "TE: trailers",
            "Proxy-Authorization: Basic abc",
            "X-Test: a\r\nInjected: b",
            "NoColonHere",
        ] {
            assert!(parse_request_headers(bad.as_bytes()).is_err(), "{bad}");
        }
        let ok = parse_request_headers(b"Accept: application/json\nX-Custom: hello\n").unwrap();
        assert_eq!(ok.len(), 2);
    }
}
