//! The relay's leg to the upstream HTTP proxy: one bound session per browser
//! socket, over HTTP/1.1 Upgrade or HTTP/2 extended CONNECT (RFC 8441).

use super::capsule::{is_true, parse_public_addresses};
use super::BIND_PATH;
use crate::proxy_server::{
  connect_authority, read_http_head, tls_wrap_upstream_hop, upstream_endpoint, upstream_userpass,
  BoxedAsyncStream, MAX_HTTP_HEADER_BUFFER, UPSTREAM_DIAL_TIMEOUT,
};
use hyper::body::Bytes;
use hyper::http::{Method, Request};
use std::fmt;
use std::io;
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

const ALPN_H2: &str = "h2";
const ALPN_HTTP1: &str = "http/1.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpVersion {
  Http1,
  Http2,
}

impl HttpVersion {
  pub const fn label(self) -> &'static str {
    match self {
      HttpVersion::Http1 => "h1",
      HttpVersion::Http2 => "h2",
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hop {
  /// `http` and `https`: both are plaintext CONNECT proxies in Donut.
  Plain,
  /// `httpstls`: TLS to the proxy, ALPN `h2` then `http/1.1`.
  Tls,
  /// HTTP/2 without TLS, so tests can run an h2 proxy on loopback.
  #[cfg(test)]
  PlainH2,
}

/// An HTTP proxy that may grant bound CONNECT-UDP sessions.
#[derive(Clone)]
pub struct BindUpstream {
  host: String,
  port: u16,
  hop: Hop,
  authorization: Option<String>,
}

impl BindUpstream {
  /// `None` for every upstream that is not an HTTP proxy.
  pub fn from_url(upstream_url: &str) -> Option<Self> {
    let url = Url::parse(upstream_url).ok()?;
    let (hop, fallback_port) = match url.scheme() {
      "http" | "https" => (Hop::Plain, 8080),
      "httpstls" => (Hop::Tls, 443),
      _ => return None,
    };
    let (host, port) = upstream_endpoint(&url, fallback_port);
    let (username, password) = upstream_userpass(&url);
    let authorization = (!username.is_empty()).then(|| {
      use base64::{engine::general_purpose, Engine as _};
      format!(
        "Basic {}",
        general_purpose::STANDARD.encode(format!("{username}:{password}"))
      )
    });
    Some(Self {
      host: host.to_string(),
      port,
      hop,
      authorization,
    })
  }

  pub fn from_settings(settings: &crate::browser::ProxySettings) -> Option<Self> {
    Self::from_url(&crate::proxy_manager::ProxyManager::build_proxy_url(
      settings,
    ))
  }

  #[cfg(test)]
  pub fn cleartext(port: u16, http: HttpVersion) -> Self {
    Self {
      host: "127.0.0.1".to_string(),
      port,
      hop: match http {
        HttpVersion::Http1 => Hop::Plain,
        HttpVersion::Http2 => Hop::PlainH2,
      },
      authorization: None,
    }
  }

  #[cfg(test)]
  pub fn with_authorization(mut self, authorization: &str) -> Self {
    self.authorization = Some(authorization.to_string());
    self
  }

  fn authority(&self) -> String {
    connect_authority(&self.host, self.port)
  }
}

/// Why no bound session came up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindError {
  /// The proxy answered, and not with a bound session.
  Refused(String),
  /// The proxy asked for credentials (407).
  AuthRequired,
  /// No answer: dial, TLS, a broken stream, or a reply that is not HTTP.
  Unreachable(String),
}

impl fmt::Display for BindError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      BindError::Refused(answer) => write!(f, "refused: {answer}"),
      BindError::AuthRequired => f.write_str("proxy authentication required"),
      BindError::Unreachable(err) => write!(f, "unreachable: {err}"),
    }
  }
}

fn unreachable(err: impl fmt::Display) -> BindError {
  BindError::Unreachable(err.to_string())
}

/// What a session is for, and so what the request for it asks.
enum Ask {
  /// Any destination: the bind extension.
  Bind,
  /// One destination, named in the path.
  Target(String),
}

impl Ask {
  fn path(&self) -> &str {
    match self {
      Ask::Bind => BIND_PATH,
      Ask::Target(path) => path,
    }
  }
}

/// Opens CONNECT-UDP sessions to one upstream. HTTP/2 sessions share one
/// connection, kept until it fails.
pub struct BindClient {
  upstream: BindUpstream,
  h2: tokio::sync::Mutex<SharedH2>,
}

#[derive(Default)]
struct SharedH2 {
  /// Counts the connections made, so a caller can say which one failed it.
  generation: u64,
  sender: Option<h2::client::SendRequest<Bytes>>,
}

impl SharedH2 {
  fn keep(&mut self, sender: h2::client::SendRequest<Bytes>) -> Route {
    self.generation += 1;
    self.sender = Some(sender.clone());
    Route::H2 {
      generation: self.generation,
      sender,
    }
  }
}

/// Where the next session goes: a stream on the shared HTTP/2 connection,
/// or a connection of its own when the proxy chose HTTP/1.1.
enum Route {
  H2 {
    generation: u64,
    sender: h2::client::SendRequest<Bytes>,
  },
  H1(BoxedAsyncStream),
}

impl BindClient {
  pub fn new(upstream: BindUpstream) -> Self {
    Self {
      upstream,
      h2: tokio::sync::Mutex::new(SharedH2::default()),
    }
  }

  /// A bound session.
  pub async fn open(&self) -> Result<BindSession, BindError> {
    self.open_for(&Ask::Bind).await
  }

  /// A session with one destination. The proxy resolves `host`.
  pub async fn open_target(&self, host: &str, port: u16) -> Result<BindSession, BindError> {
    self
      .open_for(&Ask::Target(super::target_path(host, port)))
      .await
  }

  async fn open_for(&self, ask: &Ask) -> Result<BindSession, BindError> {
    if self.upstream.hop == Hop::Plain {
      let tcp = self.dial().await?;
      return self.open_h1(ask, Box::new(tcp)).await;
    }
    // A connection the proxy has given up on (GOAWAY) can still look ready;
    // its first failure sends the session to a new one, once.
    let mut failed = None;
    loop {
      match self.connection(failed).await? {
        Route::H1(stream) => return self.open_h1(ask, stream).await,
        Route::H2 { generation, sender } => match self.open_h2(ask, sender).await {
          Err(BindError::Unreachable(e)) if failed.is_none() => {
            log::debug!("CONNECT-UDP h2 stream failed; dialing again err=\"{e}\"");
            failed = Some(generation);
          }
          opened => return opened,
        },
      }
    }
  }

  /// The shared HTTP/2 connection, made when there is none or when it is
  /// the one that `failed`.
  async fn connection(&self, failed: Option<u64>) -> Result<Route, BindError> {
    let mut shared = self.h2.lock().await;
    if let Some(sender) = shared.sender.take() {
      if failed != Some(shared.generation) {
        match sender.ready().await {
          Ok(sender) => {
            shared.sender = Some(sender.clone());
            return Ok(Route::H2 {
              generation: shared.generation,
              sender,
            });
          }
          Err(e) => log::debug!("CONNECT-UDP h2 connection ended; dialing again err=\"{e}\""),
        }
      }
    }
    let tcp = self.dial().await?;
    #[cfg(test)]
    if self.upstream.hop == Hop::PlainH2 {
      return Ok(shared.keep(h2_connect(tcp).await?));
    }
    let tls = tls_wrap_upstream_hop(tcp, &self.upstream.host, &[ALPN_H2, ALPN_HTTP1])
      .await
      .map_err(unreachable)?;
    if tls.get_ref().negotiated_alpn().ok().flatten().as_deref() != Some(ALPN_H2.as_bytes()) {
      return Ok(Route::H1(Box::new(tls)));
    }
    Ok(shared.keep(h2_connect(tls).await?))
  }

  async fn dial(&self) -> Result<tokio::net::TcpStream, BindError> {
    let tcp = crate::dialer::connect_host(
      "upstream proxy",
      &self.upstream.host,
      self.upstream.port,
      UPSTREAM_DIAL_TIMEOUT,
    )
    .await
    .map_err(unreachable)?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp)
  }

  async fn open_h1(
    &self,
    ask: &Ask,
    mut stream: BoxedAsyncStream,
  ) -> Result<BindSession, BindError> {
    let mut request = format!(
      "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\n",
      ask.path(),
      self.upstream.authority()
    );
    if matches!(ask, Ask::Bind) {
      request.push_str("Connect-UDP-Bind: ?1\r\n");
    }
    if let Some(authorization) = &self.upstream.authorization {
      request.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    request.push_str("\r\n");
    stream
      .write_all(request.as_bytes())
      .await
      .map_err(unreachable)?;
    let (head, rest) = match read_http_head(&mut stream, MAX_HTTP_HEADER_BUFFER).await {
      Ok(read) => read,
      // The proxy took the request and hung up: its way of saying no.
      Err(e)
        if e.downcast_ref::<io::Error>().map(io::Error::kind)
          == Some(io::ErrorKind::UnexpectedEof) =>
      {
        return Err(BindError::Refused(e.to_string()))
      }
      Err(e) => return Err(unreachable(e)),
    };
    let head = super::Head::parse(&head).ok_or_else(|| unreachable("not an HTTP response"))?;
    let status = head
      .status()
      .ok_or_else(|| unreachable("not an HTTP response"))?;
    let public_addresses = accepted(
      ask,
      status == 101,
      status,
      &head.start,
      head.header("connect-udp-bind").as_deref(),
      head.header("proxy-public-address").as_deref(),
    )?;
    Ok(BindSession {
      public_addresses,
      http: HttpVersion::Http1,
      io: SessionIo::H1 {
        stream,
        pending: rest,
        buffer: vec![0; 64 * 1024],
      },
    })
  }

  async fn open_h2(
    &self,
    ask: &Ask,
    mut sender: h2::client::SendRequest<Bytes>,
  ) -> Result<BindSession, BindError> {
    if !sender.is_extended_connect_protocol_enabled() {
      return Err(BindError::Refused(
        "h2 without SETTINGS_ENABLE_CONNECT_PROTOCOL".to_string(),
      ));
    }
    let mut request = Request::builder()
      .method(Method::CONNECT)
      .uri(format!(
        "https://{}{}",
        self.upstream.authority(),
        ask.path()
      ))
      .header("capsule-protocol", "?1");
    if matches!(ask, Ask::Bind) {
      request = request.header("connect-udp-bind", "?1");
    }
    if let Some(authorization) = &self.upstream.authorization {
      request = request.header("proxy-authorization", authorization);
    }
    let mut request = request.body(()).map_err(unreachable)?;
    request
      .extensions_mut()
      .insert(h2::ext::Protocol::from_static("connect-udp"));
    let (response, send) = sender.send_request(request, false).map_err(unreachable)?;
    let response = response.await.map_err(|e| {
      // A stream the proxy reset is a refusal; a connection that failed is not.
      if e.is_reset() && e.is_remote() && !e.is_go_away() {
        BindError::Refused(e.to_string())
      } else {
        unreachable(e)
      }
    })?;
    let status = response.status().as_u16();
    let header = |name: &str| {
      let values: Vec<&str> = response
        .headers()
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
      (!values.is_empty()).then(|| values.join(", "))
    };
    let public_addresses = accepted(
      ask,
      (200..300).contains(&status),
      status,
      &format!(":status {status}"),
      header("connect-udp-bind").as_deref(),
      header("proxy-public-address").as_deref(),
    )?;
    Ok(BindSession {
      public_addresses,
      http: HttpVersion::Http2,
      io: SessionIo::H2 {
        send,
        recv: response.into_body(),
      },
    })
  }
}

/// The public addresses of a granted session (a bound one has them), or why
/// it was not granted.
fn accepted(
  ask: &Ask,
  success: bool,
  status: u16,
  answer: &str,
  bind: Option<&str>,
  public_address: Option<&str>,
) -> Result<Vec<SocketAddr>, BindError> {
  if status == 407 {
    return Err(BindError::AuthRequired);
  }
  if success && matches!(ask, Ask::Target(_)) {
    return Ok(Vec::new());
  }
  if !success || !bind.is_some_and(is_true) {
    return Err(BindError::Refused(answer.to_string()));
  }
  let addresses = public_address
    .map(parse_public_addresses)
    .unwrap_or_default();
  if addresses.is_empty() {
    return Err(BindError::Refused("no Proxy-Public-Address".to_string()));
  }
  Ok(addresses)
}

/// HTTP/2 to the proxy, once its SETTINGS are in: a PING is answered only
/// after the SETTINGS frame that opens the connection.
async fn h2_connect<S>(io: S) -> Result<h2::client::SendRequest<Bytes>, BindError>
where
  S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
  let (sender, mut connection) = h2::client::handshake(io).await.map_err(unreachable)?;
  let mut pings = connection
    .ping_pong()
    .ok_or_else(|| unreachable("h2 ping taken"))?;
  tokio::spawn(async move {
    if let Err(e) = connection.await {
      log::debug!("CONNECT-UDP h2 connection closed err=\"{e}\"");
    }
  });
  pings.ping(h2::Ping::opaque()).await.map_err(unreachable)?;
  Ok(sender)
}

/// One session: the capsule stream to and from the proxy.
pub struct BindSession {
  pub public_addresses: Vec<SocketAddr>,
  pub http: HttpVersion,
  io: SessionIo,
}

enum SessionIo {
  H1 {
    stream: BoxedAsyncStream,
    /// Capsules that came in with the 101.
    pending: Vec<u8>,
    buffer: Vec<u8>,
  },
  H2 {
    send: h2::SendStream<Bytes>,
    recv: h2::RecvStream,
  },
}

impl BindSession {
  pub async fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
    match &mut self.io {
      SessionIo::H1 { stream, .. } => stream.write_all(bytes).await,
      SessionIo::H2 { send, .. } => {
        let mut rest = Bytes::copy_from_slice(bytes);
        // Flow control: what the proxy has not made room for waits here, so
        // a stalled proxy slows the browser down instead of filling memory.
        while !rest.is_empty() {
          send.reserve_capacity(rest.len());
          let mut granted = send.capacity();
          while granted == 0 {
            granted = match std::future::poll_fn(|cx| send.poll_capacity(cx)).await {
              Some(Ok(granted)) => granted,
              Some(Err(e)) => return Err(io::Error::other(e)),
              None => return Err(io::ErrorKind::BrokenPipe.into()),
            };
          }
          let chunk = rest.split_to(granted.min(rest.len()));
          send.send_data(chunk, false).map_err(io::Error::other)?;
        }
        Ok(())
      }
    }
  }

  /// The next bytes of the proxy's capsule stream; `None` once it ended.
  pub async fn recv(&mut self) -> io::Result<Option<Bytes>> {
    match &mut self.io {
      SessionIo::H1 {
        stream,
        pending,
        buffer,
      } => {
        if !pending.is_empty() {
          return Ok(Some(Bytes::from(std::mem::take(pending))));
        }
        let read = stream.read(buffer).await?;
        Ok((read > 0).then(|| Bytes::copy_from_slice(&buffer[..read])))
      }
      SessionIo::H2 { recv, .. } => match recv.data().await {
        None => Ok(None),
        Some(Err(e)) => Err(io::Error::other(e)),
        Some(Ok(data)) => {
          let _ = recv.flow_control().release_capacity(data.len());
          Ok(Some(data))
        }
      },
    }
  }

  pub async fn close(self) {
    match self.io {
      SessionIo::H1 { mut stream, .. } => {
        let _ = stream.shutdown().await;
      }
      SessionIo::H2 { mut send, .. } => send.send_reset(h2::Reason::CANCEL),
    }
  }
}
