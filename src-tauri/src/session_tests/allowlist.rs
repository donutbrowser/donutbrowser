//! Which hosts a session test may reach.
//!
//! An entry is an exact host (`example.com`, `пример.рф`, `10.0.0.5`,
//! `[::1]`) or a wildcard over the subdomains of one (`*.example.com`, which
//! does not take `example.com` itself), optionally with a port
//! (`example.com:8443`). Names are compared in their ASCII (punycode) form,
//! the form Chromium puts in a request URL. The decision is applied to every
//! request the browser makes, each hop of a redirect included.

use std::net::IpAddr;
use url::Host;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pattern {
  Exact(String),
  /// The suffix after `*.`: matches strict subdomains only.
  Subdomains(String),
  Ip(IpAddr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
  pattern: Pattern,
  port: Option<u16>,
}

/// Why an allowlist entry was refused. The string is the reason the UI
/// translates (`sessionTests.reasons.<reason>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryError {
  Empty,
  InvalidDomain,
  WildcardTooBroad,
  InvalidPort,
}

impl EntryError {
  pub fn reason(self) -> &'static str {
    match self {
      EntryError::Empty => "empty",
      EntryError::InvalidDomain => "invalid_domain",
      EntryError::WildcardTooBroad => "wildcard_too_broad",
      EntryError::InvalidPort => "invalid_port",
    }
  }
}

fn parse_port(raw: &str) -> Result<u16, EntryError> {
  match raw.parse::<u16>() {
    Ok(0) | Err(_) => Err(EntryError::InvalidPort),
    Ok(port) => Ok(port),
  }
}

/// Split `host[:port]`, where an IPv6 host is bracketed when a port follows.
fn split_port(raw: &str) -> Result<(&str, Option<u16>), EntryError> {
  if let Some(rest) = raw.strip_prefix('[') {
    let (host, after) = rest.split_once(']').ok_or(EntryError::InvalidDomain)?;
    return match after {
      "" => Ok((host, None)),
      _ => {
        let port = after.strip_prefix(':').ok_or(EntryError::InvalidDomain)?;
        Ok((host, Some(parse_port(port)?)))
      }
    };
  }
  match raw.matches(':').count() {
    0 => Ok((raw, None)),
    // An unbracketed IPv6 address carries no port.
    1 => {
      let (host, port) = raw.split_once(':').unwrap_or((raw, ""));
      Ok((host, Some(parse_port(port)?)))
    }
    _ => Ok((raw, None)),
  }
}

fn ascii_domain(raw: &str) -> Result<Host<String>, EntryError> {
  let trimmed = raw.trim_end_matches('.');
  if trimmed.is_empty() || trimmed.contains('*') {
    return Err(EntryError::InvalidDomain);
  }
  if let Ok(ip) = trimmed.parse::<std::net::Ipv6Addr>() {
    return Ok(Host::Ipv6(ip));
  }
  match Host::parse(trimmed) {
    Ok(Host::Domain(domain)) => {
      let domain = domain.to_ascii_lowercase();
      let labels_ok = domain.split('.').all(|label| {
        !label.is_empty()
          && label.len() <= 63
          && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
      });
      if labels_ok && domain.len() <= 253 {
        Ok(Host::Domain(domain))
      } else {
        Err(EntryError::InvalidDomain)
      }
    }
    Ok(host) => Ok(host),
    Err(_) => Err(EntryError::InvalidDomain),
  }
}

impl Entry {
  pub fn parse(raw: &str) -> Result<Entry, EntryError> {
    let mut text = raw.trim().to_lowercase();
    if text.is_empty() {
      return Err(EntryError::Empty);
    }
    for scheme in ["http://", "https://"] {
      if let Some(rest) = text.strip_prefix(scheme) {
        text = rest.to_string();
      }
    }
    let text = text.trim_end_matches('/');
    if text.is_empty() {
      return Err(EntryError::Empty);
    }
    if text.contains(['/', '?', '#', '@', ' ']) {
      return Err(EntryError::InvalidDomain);
    }
    let (host, port) = split_port(text)?;
    if let Some(suffix) = host.strip_prefix("*.") {
      return match ascii_domain(suffix)? {
        Host::Domain(domain) if domain.contains('.') => Ok(Entry {
          pattern: Pattern::Subdomains(domain),
          port,
        }),
        Host::Domain(_) => Err(EntryError::WildcardTooBroad),
        _ => Err(EntryError::InvalidDomain),
      };
    }
    if host == "*" {
      return Err(EntryError::WildcardTooBroad);
    }
    let pattern = match ascii_domain(host)? {
      Host::Domain(domain) => Pattern::Exact(domain),
      Host::Ipv4(ip) => Pattern::Ip(IpAddr::V4(ip)),
      Host::Ipv6(ip) => Pattern::Ip(IpAddr::V6(ip)),
    };
    Ok(Entry { pattern, port })
  }

  /// An exact host and port that is always allowed (the local test server).
  pub fn implicit(host: &str, port: u16) -> Option<Entry> {
    let mut entry = Entry::parse(host).ok()?;
    entry.port = Some(port);
    Some(entry)
  }

  fn matches(&self, host: &Host<String>, port: Option<u16>) -> bool {
    if self.port.is_some() && self.port != port {
      return false;
    }
    match (&self.pattern, host) {
      (Pattern::Exact(want), Host::Domain(have)) => want == have,
      (Pattern::Subdomains(suffix), Host::Domain(have)) => have
        .strip_suffix(suffix.as_str())
        .is_some_and(|head| head.len() > 1 && head.ends_with('.')),
      (Pattern::Ip(IpAddr::V4(want)), Host::Ipv4(have)) => want == have,
      (Pattern::Ip(IpAddr::V6(want)), Host::Ipv6(have)) => want == have,
      _ => false,
    }
  }

  /// The entry as the person would write it, in ASCII form.
  pub fn display(&self) -> String {
    let host = match &self.pattern {
      Pattern::Exact(domain) => domain.clone(),
      Pattern::Subdomains(suffix) => format!("*.{suffix}"),
      Pattern::Ip(IpAddr::V4(ip)) => ip.to_string(),
      Pattern::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
    };
    match self.port {
      Some(port) => format!("{host}:{port}"),
      None => host,
    }
  }
}

#[derive(Debug, Clone, Default)]
pub struct Allowlist {
  entries: Vec<Entry>,
}

/// The first entry that does not parse, as `(index, error)`.
pub fn validate(entries: &[String]) -> Result<Vec<Entry>, (usize, EntryError)> {
  entries
    .iter()
    .enumerate()
    .map(|(index, raw)| Entry::parse(raw).map_err(|e| (index, e)))
    .collect()
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
  HostNotAllowed,
  SchemeNotAllowed,
  Unparsable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
  Allow,
  Block {
    reason: BlockReason,
    /// The host as it appears in the URL (ASCII), or empty when unknown.
    host: String,
    scheme: String,
    port: Option<u16>,
  },
}

/// Schemes that never leave the browser.
const LOCAL_SCHEMES: [&str; 6] = [
  "about",
  "data",
  "blob",
  "chrome",
  "chrome-extension",
  "devtools",
];

impl Allowlist {
  pub fn new(entries: Vec<Entry>) -> Self {
    Self { entries }
  }

  pub fn with_implicit(mut self, extra: impl IntoIterator<Item = Entry>) -> Self {
    self.entries.extend(extra);
    self
  }

  /// Whether a host (and port) is on the list, for checks done before a
  /// request exists (a scenario URL at save time, the cookies a clear step
  /// may touch).
  pub fn allows_host(&self, host: &str, port: Option<u16>) -> bool {
    let Ok(host) = ascii_domain(host.trim_start_matches('.')) else {
      return false;
    };
    self.entries.iter().any(|entry| entry.matches(&host, port))
  }

  pub fn decide(&self, raw_url: &str) -> Decision {
    let Ok(url) = url::Url::parse(raw_url) else {
      return Decision::Block {
        reason: BlockReason::Unparsable,
        host: String::new(),
        scheme: String::new(),
        port: None,
      };
    };
    let scheme = url.scheme().to_string();
    if LOCAL_SCHEMES.contains(&scheme.as_str()) {
      return Decision::Allow;
    }
    if !matches!(scheme.as_str(), "http" | "https" | "ws" | "wss") {
      return Decision::Block {
        reason: BlockReason::SchemeNotAllowed,
        host: url.host_str().unwrap_or_default().to_string(),
        scheme,
        port: url.port(),
      };
    }
    let port = url.port_or_known_default();
    let host = match url.host() {
      Some(Host::Domain(domain)) => Host::Domain(domain.trim_end_matches('.').to_ascii_lowercase()),
      Some(Host::Ipv4(ip)) => Host::Ipv4(ip),
      Some(Host::Ipv6(ip)) => Host::Ipv6(ip),
      None => {
        return Decision::Block {
          reason: BlockReason::Unparsable,
          host: String::new(),
          scheme,
          port,
        }
      }
    };
    if self.entries.iter().any(|entry| entry.matches(&host, port)) {
      Decision::Allow
    } else {
      Decision::Block {
        reason: BlockReason::HostNotAllowed,
        host: url.host_str().unwrap_or_default().to_string(),
        scheme,
        port,
      }
    }
  }
}

/// One paused request: the decision, and whether it is a redirect hop. A
/// redirect gets no pass for coming from an allowed page: each hop is
/// checked on its own, so an allowed site cannot hand the browser to a host
/// that is not on the list.
pub fn decide_request(
  allowlist: &Allowlist,
  url: &str,
  redirected_from: Option<&str>,
) -> (Decision, bool) {
  (allowlist.decide(url), redirected_from.is_some())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn list(entries: &[&str]) -> Allowlist {
    Allowlist::new(
      entries
        .iter()
        .map(|raw| Entry::parse(raw).unwrap_or_else(|e| panic!("{raw}: {e:?}")))
        .collect(),
    )
  }

  fn allowed(list: &Allowlist, url: &str) -> bool {
    list.decide(url) == Decision::Allow
  }

  #[test]
  fn exact_hosts_match_only_themselves() {
    let list = list(&["example.com"]);
    assert!(allowed(&list, "https://example.com/"));
    assert!(allowed(&list, "http://EXAMPLE.com/path?q=1"));
    assert!(allowed(&list, "https://example.com./"));
    assert!(!allowed(&list, "https://www.example.com/"));
    assert!(!allowed(&list, "https://example.com.evil.net/"));
    assert!(!allowed(&list, "https://notexample.com/"));
    assert!(!allowed(&list, "https://example.org/"));
  }

  #[test]
  fn wildcards_take_subdomains_at_any_depth_but_not_the_apex() {
    let list = list(&["*.example.com"]);
    assert!(allowed(&list, "https://a.example.com/"));
    assert!(allowed(&list, "https://a.b.example.com/"));
    assert!(!allowed(&list, "https://example.com/"));
    assert!(!allowed(&list, "https://badexample.com/"));
    assert!(!allowed(&list, "https://a.example.com.evil.net/"));
    let both = super::Allowlist::new(vec![
      Entry::parse("example.com").unwrap(),
      Entry::parse("*.example.com").unwrap(),
    ]);
    assert!(allowed(&both, "https://example.com/"));
    assert!(allowed(&both, "https://x.example.com/"));
  }

  #[test]
  fn wildcards_must_name_a_domain() {
    assert_eq!(Entry::parse("*"), Err(EntryError::WildcardTooBroad));
    assert_eq!(Entry::parse("*.com"), Err(EntryError::WildcardTooBroad));
    assert_eq!(Entry::parse("a.*.com"), Err(EntryError::InvalidDomain));
    assert_eq!(Entry::parse("*example.com"), Err(EntryError::InvalidDomain));
    assert_eq!(Entry::parse("*.127.0.0.1"), Err(EntryError::InvalidDomain));
    assert_eq!(
      Entry::parse("**.example.com"),
      Err(EntryError::InvalidDomain)
    );
  }

  #[test]
  fn idn_entries_match_their_punycode_form() {
    let list = list(&["пример.рф", "*.bücher.de"]);
    assert!(allowed(&list, "https://xn--e1afmkfd.xn--p1ai/"));
    assert!(allowed(&list, "https://пример.рф/"));
    assert!(allowed(&list, "https://ПРИМЕР.РФ/"));
    assert!(allowed(&list, "https://shop.xn--bcher-kva.de/"));
    assert!(!allowed(&list, "https://xn--bcher-kva.de/"));
    assert_eq!(
      Entry::parse("пример.рф").unwrap().display(),
      "xn--e1afmkfd.xn--p1ai"
    );
    let punycode = list_of("xn--e1afmkfd.xn--p1ai");
    assert!(allowed(&punycode, "https://пример.рф/"));
  }

  fn list_of(entry: &str) -> Allowlist {
    list(&[entry])
  }

  #[test]
  fn ports_narrow_an_entry_and_default_ports_count() {
    let list = list(&["example.com:8443", "plain.example"]);
    assert!(allowed(&list, "https://example.com:8443/"));
    assert!(!allowed(&list, "https://example.com/"));
    assert!(!allowed(&list, "https://example.com:8444/"));
    assert!(allowed(&list, "http://plain.example:81/"));
    assert!(allowed(&list, "https://plain.example/"));
    let https = list_of("secure.example:443");
    assert!(allowed(&https, "https://secure.example/"));
    assert!(!allowed(&https, "http://secure.example/"));
    assert_eq!(Entry::parse("example.com:0"), Err(EntryError::InvalidPort));
    assert_eq!(
      Entry::parse("example.com:70000"),
      Err(EntryError::InvalidPort)
    );
    assert_eq!(Entry::parse("example.com:"), Err(EntryError::InvalidPort));
  }

  #[test]
  fn ip_literals_match_by_address() {
    let list = list(&["10.0.0.5", "[::1]:8080", "2001:db8::1"]);
    assert!(allowed(&list, "http://10.0.0.5/"));
    assert!(allowed(&list, "http://10.0.0.5:9000/"));
    assert!(!allowed(&list, "http://10.0.0.6/"));
    assert!(allowed(&list, "http://[::1]:8080/"));
    assert!(!allowed(&list, "http://[::1]:8081/"));
    assert!(allowed(&list, "http://[2001:db8:0:0:0:0:0:1]/"));
    // The URL parser canonicalises other IPv4 spellings first.
    assert!(allowed(&list, "http://0x0a.0.0.5/"));
    assert!(!allowed(&list_of("127.0.0.1"), "http://localhost/"));
    assert!(!allowed(&list_of("localhost"), "http://127.0.0.1/"));
  }

  #[test]
  fn entries_are_trimmed_of_scheme_and_slash_but_not_of_paths() {
    assert_eq!(
      Entry::parse("  HTTPS://Example.COM/ ").unwrap().display(),
      "example.com"
    );
    assert_eq!(
      Entry::parse("example.com/path"),
      Err(EntryError::InvalidDomain)
    );
    assert_eq!(
      Entry::parse("user@example.com"),
      Err(EntryError::InvalidDomain)
    );
    assert_eq!(Entry::parse("exa mple.com"), Err(EntryError::InvalidDomain));
    assert_eq!(Entry::parse(""), Err(EntryError::Empty));
    assert_eq!(Entry::parse("https://"), Err(EntryError::Empty));
    assert_eq!(Entry::parse("bad..example"), Err(EntryError::InvalidDomain));
    assert_eq!(
      validate(&["ok.example".into(), "*".into()]).unwrap_err(),
      (1, EntryError::WildcardTooBroad)
    );
  }

  #[test]
  fn local_schemes_pass_and_others_are_refused() {
    let list = list(&["example.com"]);
    for url in [
      "about:blank",
      "data:text/html,hi",
      "blob:https://example.com/1",
      "chrome-extension://abc/page.html",
    ] {
      assert!(allowed(&list, url), "{url}");
    }
    for url in ["file:///etc/passwd", "ftp://example.com/x"] {
      assert!(
        matches!(
          list.decide(url),
          Decision::Block {
            reason: BlockReason::SchemeNotAllowed,
            ..
          }
        ),
        "{url}"
      );
    }
    assert!(allowed(&list, "wss://example.com/socket"));
    assert!(!allowed(&list, "wss://other.example/socket"));
    assert!(matches!(
      list.decide("not a url"),
      Decision::Block {
        reason: BlockReason::Unparsable,
        ..
      }
    ));
  }

  #[test]
  fn every_redirect_hop_is_judged_on_its_own() {
    let list = list(&["example.com"]).with_implicit(Entry::implicit("127.0.0.1", 4100));
    // A first request is not a redirect.
    assert_eq!(
      decide_request(&list, "https://example.com/start", None),
      (Decision::Allow, false)
    );
    // Allowed -> allowed passes and is marked as a hop.
    assert_eq!(
      decide_request(
        &list,
        "https://example.com/next",
        Some("https://example.com/start")
      ),
      (Decision::Allow, true)
    );
    // Allowed -> not allowed is blocked even though it came from an allowed page.
    let (decision, redirect) = decide_request(
      &list,
      "https://tracker.example.net/pixel",
      Some("https://example.com/start"),
    );
    assert!(redirect);
    assert_eq!(
      decision,
      Decision::Block {
        reason: BlockReason::HostNotAllowed,
        host: "tracker.example.net".into(),
        scheme: "https".into(),
        port: Some(443),
      }
    );
    // The implicit test server is allowed only on its own port.
    assert_eq!(
      decide_request(
        &list,
        "http://127.0.0.1:4100/echo",
        Some("https://example.com/")
      )
      .0,
      Decision::Allow
    );
    assert!(matches!(
      decide_request(
        &list,
        "http://127.0.0.1:4101/echo",
        Some("http://127.0.0.1:4100/")
      )
      .0,
      Decision::Block { .. }
    ));
    // A redirect into a scheme the list cannot cover is refused.
    assert!(matches!(
      decide_request(&list, "file:///tmp/x", Some("https://example.com/")).0,
      Decision::Block {
        reason: BlockReason::SchemeNotAllowed,
        ..
      }
    ));
  }

  #[test]
  fn hosts_can_be_checked_without_a_url() {
    let list = list(&["*.example.com", "127.0.0.1:4100"]);
    assert!(list.allows_host(".a.example.com", None));
    assert!(list.allows_host("a.example.com", Some(443)));
    assert!(!list.allows_host("example.com", None));
    assert!(list.allows_host("127.0.0.1", Some(4100)));
    assert!(!list.allows_host("127.0.0.1", Some(4101)));
  }
}
