//! Proxies that are reached through other proxies.
//!
//! A saved proxy can name another saved proxy to connect through
//! (`StoredProxy::via_proxy_id`), and that one can name the next. The site
//! sees the address of the last proxy only.
//!
//! A route with more than one proxy is served by a relay: a `donut-proxy`
//! worker that listens on loopback as SOCKS5 and dials the first proxy, the
//! next one through it, and then the target. The browser's own worker, the
//! launch checks and the proxy check all get the relay's address and never the
//! last proxy's, so none of them can connect past the first one. When a relay
//! cannot be started, nothing is dialed.
//!
//! Only TCP runs through a relay. UDP is refused there, and the browser then
//! uses TCP, as with every proxy that carries no UDP.
//!
//! Requests of the app itself (Donut cloud, sync, updates) use no saved proxy
//! and so no chain.

use crate::browser::ProxySettings;
use crate::proxy_server::{proxy_endpoint, tunnel_through_proxy, BoxedAsyncStream};
use crate::proxy_storage::ProxyConfig;
use std::sync::Arc;
use url::Url;

/// Proxies on one route, the last one included.
pub const MAX_PROXIES: usize = 5;

/// The type of the stand-in for a proxy that a route names and this device
/// does not have. No dialer knows it, so the route fails instead of getting
/// shorter.
pub const MISSING: &str = "missing";

/// The proxies a relay dials through, first hop first.
#[derive(Debug)]
pub struct Route {
  proxies: Vec<Url>,
}

impl Route {
  /// The route of a worker that is a relay, `None` for every other worker.
  pub fn of_worker(config: &ProxyConfig) -> Result<Option<Arc<Self>>, String> {
    if config.via.is_empty() {
      return Ok(None);
    }
    Self::parse(config.via.iter().chain([&config.upstream_url])).map(|route| Some(Arc::new(route)))
  }

  fn parse<'a>(urls: impl IntoIterator<Item = &'a String>) -> Result<Self, String> {
    let proxies = urls
      .into_iter()
      .map(|url| {
        let url = Url::parse(url).map_err(|e| format!("Invalid proxy on the route: {e}"))?;
        proxy_endpoint(&url)?;
        Ok(url)
      })
      .collect::<Result<Vec<_>, String>>()?;
    if proxies.is_empty() || proxies.len() > MAX_PROXIES {
      return Err(format!("A route has 1 to {MAX_PROXIES} proxies"));
    }
    Ok(Self { proxies })
  }

  #[allow(clippy::len_without_is_empty)]
  pub fn len(&self) -> usize {
    self.proxies.len()
  }

  /// A stream to `host:port` through every proxy. Each proxy resolves the name
  /// of the next one, and the last one resolves `host`.
  pub(crate) async fn dial(
    &self,
    host: &str,
    port: u16,
  ) -> Result<BoxedAsyncStream, Box<dyn std::error::Error>> {
    self.dial_from(self.proxies.len(), host, port).await
  }

  /// `dial` through the first `count` proxies.
  async fn dial_from(
    &self,
    count: usize,
    host: &str,
    port: u16,
  ) -> Result<BoxedAsyncStream, Box<dyn std::error::Error>> {
    let limit = crate::proxy_server::UPSTREAM_DIAL_TIMEOUT * count as u32;
    tokio::time::timeout(limit, async {
      let (first_host, first_port) = proxy_endpoint(&self.proxies[0])?;
      let tcp = crate::dialer::connect_host(
        "first proxy",
        first_host,
        first_port,
        crate::proxy_server::UPSTREAM_DIAL_TIMEOUT,
      )
      .await?;
      let _ = tcp.set_nodelay(true);
      let mut stream: BoxedAsyncStream = Box::new(tcp);
      for (index, proxy) in self.proxies[..count].iter().enumerate() {
        let (next_host, next_port) = match self.proxies[..count].get(index + 1) {
          Some(next) => proxy_endpoint(next)?,
          None => (host, port),
        };
        stream = tunnel_through_proxy(stream, proxy, next_host, next_port).await?;
      }
      Ok(stream)
    })
    .await
    .unwrap_or_else(|_| Err("The proxies on the route timed out".into()))
  }

  /// Whether the last proxy can be reached through the ones before it. Tells a
  /// broken way to a proxy from a broken proxy.
  async fn reaches_last(&self) -> bool {
    let Some((last, before)) = self.proxies.split_last() else {
      return false;
    };
    let Ok((host, port)) = proxy_endpoint(last) else {
      return false;
    };
    before.is_empty() || self.dial_from(before.len(), host, port).await.is_ok()
  }
}

/// A running relay, with the Xray worker in front of it when the first proxy is
/// a share link. Both stop when this is dropped, unless a browser took them.
pub struct Relay {
  worker_id: String,
  port: u16,
  xray_worker_id: Option<String>,
  route: Route,
}

impl Relay {
  /// What to dial in place of the last proxy.
  pub fn local_settings(&self) -> ProxySettings {
    ProxySettings {
      proxy_type: "socks5".to_string(),
      host: "127.0.0.1".to_string(),
      port: self.port,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    }
  }

  pub fn worker_id(&self) -> &str {
    &self.worker_id
  }

  /// Ties the relay to a browser that started. False when the browser could not
  /// be recorded: nothing would stop the relay then, so the launch must fail.
  pub fn hand_to_browser(&self, browser_pid: u32) -> bool {
    crate::proxy_manager::persist_browser_identity(&self.worker_id, browser_pid)
      && self
        .xray_worker_id
        .as_deref()
        .is_none_or(|id| crate::xray_worker_runner::set_browser_pid(id, browser_pid))
  }

  /// Leaves the workers to the browser that `hand_to_browser` recorded.
  pub fn release(mut self) {
    self.worker_id.clear();
    self.xray_worker_id = None;
  }

  pub async fn reaches_last_proxy(&self) -> bool {
    self.route.reaches_last().await
  }
}

impl Drop for Relay {
  fn drop(&mut self) {
    let worker_id = std::mem::take(&mut self.worker_id);
    let xray_worker_id = self.xray_worker_id.take();
    if worker_id.is_empty() && xray_worker_id.is_none() {
      return;
    }
    tauri::async_runtime::spawn(async move {
      let _ = crate::proxy_runner::stop_proxy_process_because(&worker_id, "relay_done").await;
      if let Some(id) = xray_worker_id {
        let _ = crate::xray_worker_runner::stop_xray_worker(&id).await;
      }
    });
  }
}

/// Starts the relay for a proxy with proxies in front of it. `None` when it has
/// none. `profile_id` names the profile of a launch.
pub async fn open(
  settings: &ProxySettings,
  profile_id: Option<&str>,
) -> Result<Option<Relay>, String> {
  if settings.via.is_none() {
    return Ok(None);
  }
  let broken = || crate::backend_error("PROXY_CHAIN_BROKEN");
  let local;
  let mut proxies = settings.route();
  if proxies.len() > MAX_PROXIES || proxies.iter().any(|proxy| proxy.proxy_type == MISSING) {
    return Err(broken());
  }

  // A share link has a client of its own, which can only be the start of the
  // route: it dials its server by itself.
  let mut xray_worker_id = None;
  if crate::xray::is_xray_proxy_type(&proxies[0].proxy_type) {
    let uri = proxies[0]
      .vless_uri
      .as_deref()
      .ok_or_else(|| crate::backend_error("VLESS_CONFIG_INVALID"))?;
    let worker = crate::xray_worker_runner::start_xray_worker(profile_id, uri)
      .await
      .map_err(|e| e.to_string())?;
    local = worker.local_proxy_settings();
    xray_worker_id = Some(worker.id);
    proxies[0] = &local;
  }

  let urls: Vec<String> = proxies.iter().map(|proxy| proxy.own_url()).collect();
  let started = match Route::parse(&urls) {
    Ok(route) => crate::proxy_runner::start_relay_process(urls, profile_id.map(str::to_string))
      .await
      .map(|worker| (route, worker))
      .map_err(|e| e.to_string()),
    Err(e) => {
      log::warn!("Proxy route not usable err=\"{e}\"");
      Err(broken())
    }
  };
  let (route, worker) = match started {
    Ok(started) => started,
    Err(e) => {
      if let Some(id) = xray_worker_id {
        let _ = crate::xray_worker_runner::stop_xray_worker(&id).await;
      }
      return Err(e);
    }
  };
  // Until a browser takes it, the relay ends with this process.
  crate::proxy_manager::persist_browser_identity(&worker.id, std::process::id());
  Ok(Some(Relay {
    port: worker.local_port.unwrap_or_default(),
    worker_id: worker.id,
    xray_worker_id,
    route,
  }))
}

/// Records the new process of `profile_id`'s browser on its relays.
pub fn follow_browser(profile_id: &str, browser_pid: u32) {
  for config in crate::proxy_storage::list_proxy_configs() {
    if config.relay_for.as_deref() == Some(profile_id) {
      crate::proxy_manager::persist_browser_identity(&config.id, browser_pid);
    }
  }
}

/// Stops the relays that carry `profile_id`'s browser.
pub async fn stop_for_profile(profile_id: &str, reason: &str) {
  for config in crate::proxy_storage::list_proxy_configs() {
    if config.relay_for.as_deref() == Some(profile_id) {
      let _ = crate::proxy_runner::stop_proxy_process_because(&config.id, reason).await;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  use tokio::net::{TcpListener, TcpStream};

  /// A proxy on loopback that writes down what it is asked for and connects to
  /// `next` for every request. The names in these tests resolve nowhere, so a
  /// route works only when each proxy gets the name of the next one.
  struct TestProxy {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
  }

  impl TestProxy {
    async fn start(next: u16) -> Self {
      let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
      let port = listener.local_addr().unwrap().port();
      let asked = Arc::new(Mutex::new(Vec::new()));
      let seen = asked.clone();
      tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
          let seen = seen.clone();
          tokio::spawn(async move {
            let mut first = [0_u8; 1];
            client.peek(&mut first).await.unwrap();
            let target = match first[0] {
              5 => socks5_request(&mut client).await,
              4 => socks4_request(&mut client).await,
              _ => connect_request(&mut client).await,
            };
            seen.lock().unwrap().push(target);
            let mut server = TcpStream::connect(("127.0.0.1", next)).await.unwrap();
            let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
          });
        }
      });
      Self { port, asked }
    }

    fn asked(&self) -> Vec<String> {
      self.asked.lock().unwrap().clone()
    }
  }

  async fn connect_request(client: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
      head.push(client.read_u8().await.unwrap());
    }
    client
      .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
      .await
      .unwrap();
    let head = String::from_utf8(head).unwrap();
    head.split(' ').nth(1).unwrap().to_string()
  }

  async fn socks5_request(client: &mut TcpStream) -> String {
    let mut greeting = [0_u8; 2];
    client.read_exact(&mut greeting).await.unwrap();
    let mut methods = vec![0_u8; greeting[1] as usize];
    client.read_exact(&mut methods).await.unwrap();
    client.write_all(&[5, 0]).await.unwrap();
    let mut head = [0_u8; 5];
    client.read_exact(&mut head).await.unwrap();
    assert_eq!(head[3], 3, "a name is sent as a name");
    let mut name = vec![0_u8; head[4] as usize];
    client.read_exact(&mut name).await.unwrap();
    let port = client.read_u16().await.unwrap();
    client
      .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
      .await
      .unwrap();
    format!("{}:{port}", String::from_utf8(name).unwrap())
  }

  async fn socks4_request(client: &mut TcpStream) -> String {
    let mut head = [0_u8; 9];
    client.read_exact(&mut head).await.unwrap();
    let port = u16::from_be_bytes([head[2], head[3]]);
    let mut name = Vec::new();
    loop {
      match client.read_u8().await.unwrap() {
        0 => break,
        byte => name.push(byte),
      }
    }
    client
      .write_all(&[0, 0x5A, 0, 0, 0, 0, 0, 0])
      .await
      .unwrap();
    format!("{}:{port}", String::from_utf8(name).unwrap())
  }

  async fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      while let Ok((mut socket, _)) = listener.accept().await {
        tokio::spawn(async move {
          let (mut read, mut write) = socket.split();
          let _ = tokio::io::copy(&mut read, &mut write).await;
        });
      }
    });
    port
  }

  fn route(urls: &[String]) -> Route {
    Route::parse(urls).unwrap()
  }

  async fn echoes(stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin)) {
    stream.write_all(b"over the route").await.unwrap();
    let mut answer = [0_u8; 14];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"over the route");
  }

  #[tokio::test]
  async fn every_kind_of_proxy_reaches_the_next_one_by_name() {
    for first_kind in ["http", "https", "socks4", "socks5"] {
      for second_kind in ["http", "https", "socks4", "socks5"] {
        let second = TestProxy::start(echo_server().await).await;
        let first = TestProxy::start(second.port).await;
        let route = route(&[
          format!("{first_kind}://127.0.0.1:{}", first.port),
          format!("{second_kind}://second.invalid:4000"),
        ]);
        let mut stream = route.dial("site.invalid", 443).await.unwrap();
        echoes(&mut stream).await;
        assert_eq!(first.asked(), ["second.invalid:4000"], "{first_kind}");
        assert_eq!(second.asked(), ["site.invalid:443"], "{second_kind}");
      }
    }
  }

  #[tokio::test]
  async fn three_proxies_are_asked_in_their_order() {
    let third = TestProxy::start(echo_server().await).await;
    let second = TestProxy::start(third.port).await;
    let first = TestProxy::start(second.port).await;
    let route = route(&[
      format!("socks5://127.0.0.1:{}", first.port),
      "http://second.invalid:4000".to_string(),
      "socks5://third.invalid:5000".to_string(),
    ]);
    echoes(&mut route.dial("site.invalid", 80).await.unwrap()).await;
    assert_eq!(first.asked(), ["second.invalid:4000"]);
    assert_eq!(second.asked(), ["third.invalid:5000"]);
    assert_eq!(third.asked(), ["site.invalid:80"]);
    assert!(route.reaches_last().await);
  }

  #[tokio::test]
  async fn a_dead_first_proxy_ends_the_dial_and_is_told_from_a_dead_last_one() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
      .unwrap()
      .local_addr()
      .unwrap()
      .port();
    let second = TestProxy::start(echo_server().await).await;
    // The second proxy listens and would answer, but the way to it is dead.
    let dead_first = route(&[
      format!("socks5://127.0.0.1:{closed}"),
      format!("socks5://127.0.0.1:{}", second.port),
    ]);
    assert!(dead_first.dial("site.invalid", 443).await.is_err());
    assert!(!dead_first.reaches_last().await);
    assert!(second.asked().is_empty(), "nothing connects past the first");
  }

  #[tokio::test]
  async fn a_relay_serves_tcp_and_refuses_udp() {
    let second = TestProxy::start(echo_server().await).await;
    let first = TestProxy::start(second.port).await;
    let route = Arc::new(route(&[
      format!("http://127.0.0.1:{}", first.port),
      "socks5://second.invalid:4000".to_string(),
    ]));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(crate::socks5_local::relay_connection(stream, route.clone()));
      }
    });

    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let relay = Url::parse(&format!("socks5://127.0.0.1:{port}")).unwrap();
    let mut stream = tunnel_through_proxy(tcp, &relay, "site.invalid", 443)
      .await
      .unwrap();
    echoes(&mut stream).await;
    assert_eq!(second.asked(), ["site.invalid:443"]);

    let mut udp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    udp.write_all(&[5, 1, 0]).await.unwrap();
    let mut method = [0_u8; 2];
    udp.read_exact(&mut method).await.unwrap();
    udp
      .write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0])
      .await
      .unwrap();
    let mut answer = [0_u8; 2];
    udp.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer, [5, 7], "UDP ASSOCIATE is not supported");
  }

  #[test]
  fn only_a_worker_with_proxies_in_front_is_a_relay() {
    let config = |upstream: &str, via: &[&str]| {
      ProxyConfig::new("id".to_string(), upstream.to_string(), None)
        .as_relay(via.iter().map(|url| url.to_string()).collect(), None)
    };
    let last = "socks5://user:pass@last.example:1080";
    assert!(Route::of_worker(&config(last, &[])).unwrap().is_none());
    let route = Route::of_worker(&config(last, &["http://first.example:8080"]))
      .unwrap()
      .unwrap();
    assert_eq!(route.len(), 2);
    // A proxy it cannot speak to stops the worker. It never skips one.
    for unusable in ["vless://first.example:443", "missing://", "not a url", ""] {
      assert!(
        Route::of_worker(&config(last, &[unusable])).is_err(),
        "{unusable}"
      );
    }
    let five = ["http://first.example:8080"; MAX_PROXIES];
    assert!(Route::of_worker(&config(last, &five)).is_err());
  }

  #[tokio::test]
  async fn a_proxy_without_others_in_front_needs_no_relay() {
    let settings = ProxySettings {
      proxy_type: "http".to_string(),
      host: "proxy.example".to_string(),
      port: 8080,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    };
    assert!(open(&settings, None).await.unwrap().is_none());
    let gone = ProxySettings {
      via: Some(Box::new(ProxySettings {
        proxy_type: MISSING.to_string(),
        ..settings.clone()
      })),
      ..settings
    };
    let error = open(&gone, None).await.err().unwrap();
    assert!(error.contains("PROXY_CHAIN_BROKEN"));
  }
}
