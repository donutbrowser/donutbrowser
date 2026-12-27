//! QUIC sessions through a real worker, and where their datagrams go.

#[path = "support/connect_udp_proxy.rs"]
mod connect_udp_proxy;
#[path = "support/socks5_udp_proxy.rs"]
mod socks5_udp_proxy;

use connect_udp_proxy::{BindProxy, Options, TargetSession};
use serde_json::Value;
use socks5_udp_proxy::{Mode, Socks5UdpProxy};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const DONUT_PROXY: &str = env!("CARGO_BIN_EXE_donut-proxy");
const ORIGIN: &str = "quic-origin.example";

/// A worker that serves SOCKS5, as a browser launch starts it. Stopped when
/// it goes out of scope.
struct Worker {
  data: tempfile::TempDir,
  id: String,
  port: u16,
}

impl Worker {
  async fn start(upstream: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
    let data = tempfile::tempdir()?;
    let output = tokio::process::Command::new(DONUT_PROXY)
      .args(["proxy", "start", "--local-protocol", "socks5", "--upstream"])
      .arg(upstream)
      .env("DONUTBROWSER_DATA_ROOT", data.path())
      .output()
      .await?;
    if !output.status.success() {
      return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    let started: Value = serde_json::from_slice(&output.stdout)?;
    Ok(Self {
      data,
      id: started["id"].as_str().ok_or("no id")?.to_string(),
      port: started["localPort"].as_u64().ok_or("no port")? as u16,
    })
  }
}

impl Drop for Worker {
  fn drop(&mut self) {
    let _ = std::process::Command::new(DONUT_PROXY)
      .args(["proxy", "stop", "--id", &self.id])
      .env("DONUTBROWSER_DATA_ROOT", self.data.path())
      .output();
  }
}

async fn echoes(session: &mut TargetSession) {
  for payload in [&b"\xC0initial"[..], &[7u8; 1250][..]] {
    session.send(payload).await;
    assert_eq!(session.recv().await.as_deref(), Some(payload));
  }
}

fn status(refused: Option<String>) -> String {
  refused
    .expect("the session must be refused")
    .split(' ')
    .nth(1)
    .unwrap_or_default()
    .to_string()
}

/// Every way a proxy treats UDP, and each way a session can lose its route.
async fn every_route() -> TestResult {
  let proxy = Socks5UdpProxy::start(Mode::Carries).await;
  let worker = Worker::start(&format!("socks5://127.0.0.1:{}", proxy.port)).await?;
  let mut session = TargetSession::open(worker.port, ORIGIN, 443).await?;
  echoes(&mut session).await;
  assert!(proxy.targets().contains(&ORIGIN.to_string()));

  // The proxy goes silent in mid-session, then restarts without UDP.
  proxy.set_mode(Mode::Silent);
  session.send(b"\xC0lost").await;
  assert_eq!(session.recv().await, None);
  proxy.set_mode(Mode::Refuses);
  proxy.cut();
  assert!(session.closes().await);
  let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
  assert_eq!(status(refused), "502");

  // The worker stops in mid-session.
  proxy.set_mode(Mode::Carries);
  let mut session = TargetSession::open(worker.port, ORIGIN, 443).await?;
  echoes(&mut session).await;
  drop(worker);
  assert!(session.closes().await);

  // The proxy is gone.
  let gone = proxy.port;
  drop(proxy);
  for upstream in [
    format!("socks5://127.0.0.1:{gone}"),
    "socks4://127.0.0.1:9".to_string(),
  ] {
    let worker = Worker::start(&upstream).await?;
    let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
    assert_eq!(status(refused), "501", "{upstream}");
  }

  for mode in [Mode::Silent, Mode::Refuses] {
    let proxy = Socks5UdpProxy::start(mode).await;
    let worker = Worker::start(&format!("socks5://127.0.0.1:{}", proxy.port)).await?;
    let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
    assert_eq!(status(refused), "501", "{mode:?}");
    assert!(!proxy.targets().contains(&ORIGIN.to_string()));
  }

  let http = BindProxy::start(Options {
    targets: true,
    ..Options::default()
  })
  .await;
  let worker = Worker::start(&format!("http://127.0.0.1:{}", http.h1_port)).await?;
  let mut session = TargetSession::open(worker.port, ORIGIN, 443).await?;
  echoes(&mut session).await;
  assert!(http.stats().named.contains(&format!("{ORIGIN}/443")));

  let refusing = BindProxy::start(Options::default()).await;
  let worker = Worker::start(&format!("http://127.0.0.1:{}", refusing.h1_port)).await?;
  let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
  assert_eq!(status(refused), "501");
  Ok(())
}

#[tokio::test]
async fn sessions_follow_the_route_through_a_worker() -> TestResult {
  every_route().await
}

/// Captures every packet sent on every interface while the sessions above run.
/// Needs CAP_NET_RAW, and a machine or container where nothing else sends
/// UDP: `cargo test --test quic_route -- --ignored` as root.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "captures packets, so it needs CAP_NET_RAW"]
async fn with_a_proxy_no_udp_leaves_from_this_computer() -> TestResult {
  let capture = capture::Capture::start()?;
  every_route().await?;
  // The capture sees a leak when there is one.
  let canary = std::net::UdpSocket::bind("0.0.0.0:0")?;
  canary.send_to(b"canary", "192.0.2.1:9")?;
  tokio::time::sleep(std::time::Duration::from_millis(300)).await;
  let packets = capture.stop();

  let leaves = |packet: &&capture::Udp| !packet.to.ip().is_loopback();
  let (canaries, left): (Vec<_>, Vec<_>) = packets
    .iter()
    .filter(leaves)
    .partition(|packet| packet.payload == b"canary");
  assert_eq!(canaries.len(), 1, "the capture must see what leaves");
  // The worker looks up the STUN server for WebRTC at start. That names no
  // site, and it is the only thing that may leave.
  let leaks: Vec<_> = left
    .iter()
    .filter(|packet| {
      !(packet.to.port() == 53 && packet.payload.windows(4).any(|part| part == b"stun"))
    })
    .collect();
  assert!(leaks.is_empty(), "UDP left this computer: {leaks:?}");
  let label = ORIGIN.split('.').next().unwrap().as_bytes();
  assert!(
    !packets.iter().any(
      |packet| (packet.to.port() == 53 || packet.from.port() == 53)
        && packet
          .payload
          .windows(label.len())
          .any(|part| part == label)
    ),
    "the origin was looked up on this computer"
  );
  let on_loopback = packets.iter().filter(|p| p.to.ip().is_loopback()).count();
  assert!(on_loopback > 4, "the sessions' own datagrams were captured");
  println!(
    "captured udp={} to_proxy_or_back={on_loopback} left={} leaks=0",
    packets.len(),
    left.len()
  );
  Ok(())
}

#[cfg(target_os = "linux")]
mod capture {
  use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
  use std::sync::atomic::{AtomicBool, Ordering};
  use std::sync::Arc;

  #[derive(Debug)]
  pub struct Udp {
    pub from: SocketAddr,
    pub to: SocketAddr,
    pub payload: Vec<u8>,
  }

  pub struct Capture {
    stop: Arc<AtomicBool>,
    reader: std::thread::JoinHandle<Vec<Udp>>,
  }

  impl Capture {
    /// A packet socket without an address hears every interface.
    pub fn start() -> std::io::Result<Self> {
      let protocol = (libc::ETH_P_ALL as u16).to_be();
      let socket = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_DGRAM, protocol.into()) };
      if socket < 0 {
        return Err(std::io::Error::last_os_error());
      }
      let wait = libc::timeval {
        tv_sec: 0,
        tv_usec: 100_000,
      };
      let set = unsafe {
        libc::setsockopt(
          socket,
          libc::SOL_SOCKET,
          libc::SO_RCVTIMEO,
          (&raw const wait).cast(),
          std::mem::size_of_val(&wait) as libc::socklen_t,
        )
      };
      if set != 0 {
        return Err(std::io::Error::last_os_error());
      }
      let stop = Arc::new(AtomicBool::new(false));
      let stopped = stop.clone();
      let reader = std::thread::spawn(move || {
        let mut packets = Vec::new();
        let mut buffer = vec![0u8; 65_536];
        while !stopped.load(Ordering::Relaxed) {
          let mut from: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
          let mut from_len = std::mem::size_of_val(&from) as libc::socklen_t;
          let read = unsafe {
            libc::recvfrom(
              socket,
              buffer.as_mut_ptr().cast(),
              buffer.len(),
              0,
              (&raw mut from).cast(),
              &raw mut from_len,
            )
          };
          // What the network sends here is not this computer's doing.
          if read > 0 && from.sll_pkttype == libc::PACKET_OUTGOING {
            packets.extend(udp(&buffer[..read as usize]));
          }
        }
        unsafe { libc::close(socket) };
        packets
      });
      Ok(Self { stop, reader })
    }

    pub fn stop(self) -> Vec<Udp> {
      self.stop.store(true, Ordering::Relaxed);
      self.reader.join().unwrap()
    }
  }

  fn udp(packet: &[u8]) -> Option<Udp> {
    let (from, to, rest): (IpAddr, IpAddr, &[u8]) = match packet.first()? >> 4 {
      4 if packet.get(9) == Some(&17) => {
        let v4 = |at: usize| {
          Some(Ipv4Addr::from(
            <[u8; 4]>::try_from(packet.get(at..at + 4)?).ok()?,
          ))
        };
        let header = usize::from(packet[0] & 0x0F) * 4;
        (v4(12)?.into(), v4(16)?.into(), packet.get(header..)?)
      }
      6 if packet.get(6) == Some(&17) => {
        let v6 = |at: usize| {
          Some(Ipv6Addr::from(
            <[u8; 16]>::try_from(packet.get(at..at + 16)?).ok()?,
          ))
        };
        (v6(8)?.into(), v6(24)?.into(), packet.get(40..)?)
      }
      _ => return None,
    };
    let port = |at: usize| Some(u16::from_be_bytes([*rest.get(at)?, *rest.get(at + 1)?]));
    Some(Udp {
      from: SocketAddr::new(from, port(0)?),
      to: SocketAddr::new(to, port(2)?),
      payload: rest.get(8..)?.to_vec(),
    })
  }
}
