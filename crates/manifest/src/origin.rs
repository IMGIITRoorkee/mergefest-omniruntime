//! Normalized HTTP(S) origins for network capability allowlists.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Scheme {
    Http,
    Https,
}

impl Scheme {
    fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }

    fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
        }
    }
}

/// A normalized `(scheme, host, port)` origin, such as `https://api.example.com`
/// (port 443) or `http://127.0.0.1:8080`.
///
/// Origins have no path, query, fragment, userinfo, or wildcards.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Origin {
    scheme: Scheme,
    host: String,
    port: u16,
}

impl Origin {
    /// Parses and normalizes an origin string from `app.toml` or `--allow-origin`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.is_empty() || raw.trim() != raw {
            return Err(format!(
                "`{raw}` is not a valid origin: expected `https://host` or `https://host:port`"
            ));
        }
        if raw.contains('?') || raw.contains('#') {
            return Err(format!(
                "`{raw}` must not include a query or fragment; give only `scheme://host[:port]`"
            ));
        }
        let url = Url::parse(raw).map_err(|err| format!("`{raw}` is not a valid origin: {err}"))?;
        let scheme = match url.scheme() {
            "https" => Scheme::Https,
            "http" => Scheme::Http,
            other => {
                return Err(format!(
                    "`{raw}` uses unsupported scheme `{other}`: only `https` and `http` are allowed"
                ));
            }
        };
        if !url.username().is_empty() || url.password().is_some() {
            return Err(format!("`{raw}` must not include userinfo (`user@`)"));
        }
        let after_scheme = raw
            .split_once("://")
            .map(|(_, rest)| rest)
            .ok_or_else(|| format!("`{raw}` must use `scheme://host[:port]`"))?;
        if after_scheme.contains('@') {
            return Err(format!("`{raw}` must not include userinfo (`user@`)"));
        }
        if after_scheme.contains('/') || url.path() != "/" {
            return Err(format!(
                "`{raw}` must not include a path; give only `scheme://host[:port]`"
            ));
        }
        let host = url
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| format!("`{raw}` is missing a host"))?;
        if host.contains('*') {
            return Err(format!(
                "`{raw}` must not contain wildcards; list exact origins"
            ));
        }
        let port = url
            .port_or_known_default()
            .ok_or_else(|| format!("`{raw}` is missing a port"))?;
        Ok(Self {
            scheme,
            host: host.to_owned(),
            port,
        })
    }

    /// Extracts the normalized `(scheme, host, port)` origin from a full request URL.
    pub fn from_url(url: &Url) -> Result<Self, String> {
        let scheme = match url.scheme() {
            "https" => Scheme::Https,
            "http" => Scheme::Http,
            other => {
                return Err(format!(
                    "unsupported URL scheme `{other}`: only `https` and `http` are allowed"
                ));
            }
        };
        if !url.username().is_empty() || url.password().is_some() {
            return Err("URL must not include userinfo".to_owned());
        }
        let host = url
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| "URL is missing a host".to_owned())?;
        let port = url
            .port_or_known_default()
            .ok_or_else(|| "URL is missing a port".to_owned())?;
        Ok(Self {
            scheme,
            host: host.to_owned(),
            port,
        })
    }

    /// The scheme: `"https"` or `"http"`.
    pub fn scheme(&self) -> &'static str {
        self.scheme.as_str()
    }

    /// The normalized lowercase host (IPv6 literals keep brackets, e.g. `[::1]`).
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, with defaults filled in (`443` for `https`, `80` for `http`).
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether this origin uses `https`.
    pub fn is_https(&self) -> bool {
        self.scheme == Scheme::Https
    }

    /// Whether the host is a loopback host (`localhost`, `127.0.0.0/8`, or `[::1]`).
    pub fn is_loopback_host(&self) -> bool {
        if self.host == "localhost" {
            return true;
        }
        if let Ok(v4) = self.host.parse::<Ipv4Addr>() {
            return v4.is_loopback();
        }
        if let Some(inner) = self
            .host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            && let Ok(v6) = inner.parse::<Ipv6Addr>()
        {
            return v6.is_loopback();
        }
        false
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.port == self.scheme.default_port() {
            write!(f, "{}://{}", self.scheme.as_str(), self.host)
        } else {
            write!(f, "{}://{}:{}", self.scheme.as_str(), self.host, self.port)
        }
    }
}

impl FromStr for Origin {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_and_default_ports() {
        let a: Origin = "HTTPS://API.Example.COM:443".parse().unwrap();
        let b: Origin = "https://api.example.com".parse().unwrap();
        assert_eq!(a, b);
        assert_eq!(a.scheme(), "https");
        assert_eq!(a.host(), "api.example.com");
        assert_eq!(a.port(), 443);
        assert!(a.is_https());
        assert_eq!(a.to_string(), "https://api.example.com");

        let custom: Origin = "https://api.example.com:8443".parse().unwrap();
        assert_eq!(custom.port(), 8443);
        assert_eq!(custom.to_string(), "https://api.example.com:8443");

        let http_default: Origin = "http://127.0.0.1:80".parse().unwrap();
        assert_eq!(http_default.to_string(), "http://127.0.0.1");
        assert!(http_default.is_loopback_host());
    }

    #[test]
    fn recognizes_loopback_hosts() {
        for ok in [
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://127.0.0.2:8080",
            "http://[::1]:8080",
        ] {
            let origin: Origin = ok.parse().unwrap();
            assert!(origin.is_loopback_host(), "{ok}");
        }
        for not_loopback in [
            "https://example.com",
            "https://10.0.0.1",
            "https://192.168.1.1",
            "https://[::ffff:127.0.0.1]",
        ] {
            let origin: Origin = not_loopback.parse().unwrap();
            assert!(!origin.is_loopback_host(), "{not_loopback}");
        }
    }

    #[test]
    fn rejects_paths_queries_fragments_userinfo_wildcards_and_bad_schemes() {
        for bad in [
            "",
            " https://example.com",
            "https://example.com/v1",
            "https://example.com/",
            "https://example.com?a=1",
            "https://example.com?",
            "https://example.com#frag",
            "https://example.com#",
            "https://user:pass@example.com",
            "https://@example.com",
            "https://*.example.com",
            "ftp://example.com",
            "file:///etc/passwd",
            "example.com",
        ] {
            assert!(
                Origin::parse(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
    }
}
