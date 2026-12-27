//! UDP through HTTP proxies: bound CONNECT-UDP (RFC 9298 with the
//! connect-udp-bind extension), with RFC 9297 capsules.
//!
//! Three hops:
//!
//!   browser --HTTP/1.1 Upgrade--> worker relay --h1 Upgrade or h2 CONNECT--> HTTP proxy
//!
//! The browser speaks to the worker on the worker's SOCKS5 port: a first byte
//! other than SOCKS version 5 is an HTTP request (`relay`). The relay opens
//! one bound session to the upstream proxy per browser UDP socket
//! (`upstream`) and translates the capsules between the two (`capsule`). The
//! upstream probe in `proxy_udp` finds out at worker start whether the proxy
//! binds, and in which dialect; the relay answers the browser from that.
//!
//! The same port serves plain CONNECT-UDP, one session per destination, which
//! is what HTTP/3 needs (`target`).

mod capsule;
mod relay;
mod target;
mod upstream;

pub use capsule::Dialect;
pub(crate) use capsule::{
  assign_uncompressed, datagram, CapsuleReader, FromProxy, UpstreamContexts, UNCOMPRESSED_CONTEXT,
};
pub(crate) use relay::{serve_http, BindService};
pub use upstream::HttpVersion;
pub(crate) use upstream::{BindClient, BindError, BindSession, BindUpstream};

#[cfg(test)]
#[path = "../../tests/support/connect_udp_proxy.rs"]
pub(crate) mod test_proxy;

#[cfg(test)]
pub(crate) use test_proxy as connect_udp_proxy;

#[cfg(test)]
#[path = "../../tests/support/socks5_udp_proxy.rs"]
pub(crate) mod test_socks5;

const BIND_PATH: &str = "/.well-known/masque/udp/%2A/%2A/";

const TARGET_PREFIX: &str = "/.well-known/masque/udp/";

/// The request path for a session with one destination (RFC 9298 §2).
fn target_path(host: &str, port: u16) -> String {
  format!("{TARGET_PREFIX}{}/{port}/", urlencoding::encode(host))
}

/// A parsed HTTP/1.1 head: the start line and the header fields.
struct Head {
  start: String,
  headers: Vec<(String, String)>,
}

impl Head {
  fn parse(text: &str) -> Option<Self> {
    let mut lines = text.split("\r\n");
    let start = lines.next()?.to_string();
    let headers = lines
      .take_while(|line| !line.is_empty())
      .filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        Some((name.trim().to_ascii_lowercase(), value.trim().to_string()))
      })
      .collect();
    Some(Self { start, headers })
  }

  /// Every value of a field, joined as HTTP joins repeated fields.
  fn header(&self, name: &str) -> Option<String> {
    let values: Vec<&str> = self
      .headers
      .iter()
      .filter(|(field, _)| field == name)
      .map(|(_, value)| value.as_str())
      .collect();
    (!values.is_empty()).then(|| values.join(", "))
  }

  /// The status code of a response head.
  fn status(&self) -> Option<u16> {
    let mut parts = self.start.split(' ');
    parts
      .next()
      .filter(|version| version.starts_with("HTTP/1."))?;
    parts.next()?.parse().ok()
  }
}

#[cfg(test)]
mod tests {
  use super::Head;

  #[test]
  fn a_head_reads_its_status_and_joins_repeated_fields() {
    let head = Head::parse(
      "HTTP/1.1 101 Switching Protocols\r\nConnect-UDP-Bind: ?1\r\nProxy-Public-Address: \"203.0.113.7:1\"\r\nproxy-public-address: \"[2001:db8::7]:1\"\r\n\r\n",
    )
    .unwrap();
    assert_eq!(head.status(), Some(101));
    assert_eq!(head.header("connect-udp-bind").as_deref(), Some("?1"));
    assert_eq!(
      head.header("proxy-public-address").as_deref(),
      Some("\"203.0.113.7:1\", \"[2001:db8::7]:1\"")
    );
    assert_eq!(
      Head::parse("SSH-2.0-OpenSSH\r\n\r\n").unwrap().status(),
      None
    );
  }
}
