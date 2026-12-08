//! Throughput of the WireGuard SOCKS5 worker over a link with a set round
//! trip time and rate. A WireGuard peer in this process serves a download
//! (TCP port 80) and takes an upload (port 81) through its own smoltcp stack.
//! It holds every datagram for half the round trip in each direction and
//! sends no faster than the link rate. Its TCP has no congestion control and
//! sends a whole window at the link rate, the hardest case for the worker's
//! UDP socket. The worker under test is the real one, driven through its
//! SOCKS5 port. On Linux each line also counts the datagrams the kernel
//! dropped at the worker's socket.
//!
//! `cargo test --release --lib vpn::throughput_bench -- --ignored --nocapture`

use super::socks5_server::WireGuardSocks5Server;
use super::WireGuardConfig;
use base64::Engine as _;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use smoltcp::iface::{Config as IfaceConfig, Interface, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp::{Socket as TcpSocket, SocketBuffer};
use smoltcp::time::Instant as SmolInstant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, Ipv4Address};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const PEER_IP: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const DOWNLOAD_PORT: u16 = 80;
const UPLOAD_PORT: u16 = 81;
/// Large, so that only the worker's buffers limit the window.
const PEER_TCP_BUF: usize = 16 * 1024 * 1024;
const MTU: usize = 1420;
const WARMUP: Duration = Duration::from_secs(1);
const MEASURE: Duration = Duration::from_secs(4);

/// One direction of the link: datagrams leave no faster than the rate and
/// arrive `delay` later, in order. The queue has no limit, so the link never
/// drops; only the worker's own sockets can.
struct Pipe {
  delay: Duration,
  bytes_per_sec: f64,
  free_at: Instant,
  queue: VecDeque<(Instant, Vec<u8>)>,
}

impl Pipe {
  fn new(delay: Duration, mbit: f64) -> Self {
    Self {
      delay,
      bytes_per_sec: mbit * 1e6 / 8.0,
      free_at: Instant::now(),
      queue: VecDeque::new(),
    }
  }

  fn push(&mut self, now: Instant, datagram: Vec<u8>) {
    let start = self.free_at.max(now);
    self.free_at = start + Duration::from_secs_f64(datagram.len() as f64 / self.bytes_per_sec);
    self.queue.push_back((self.free_at + self.delay, datagram));
  }

  fn pop(&mut self, now: Instant) -> Option<Vec<u8>> {
    match self.queue.front() {
      Some((due, _)) if *due <= now => self.queue.pop_front().map(|(_, datagram)| datagram),
      _ => None,
    }
  }
}

#[derive(Default)]
struct Queues {
  rx: VecDeque<Vec<u8>>,
  tx: VecDeque<Vec<u8>>,
}

struct Rx(Vec<u8>);
struct Tx<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Rx {
  fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
    f(&self.0)
  }
}

impl TxToken for Tx<'_> {
  fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
    let mut packet = vec![0; len];
    let result = f(&mut packet);
    self.0.push_back(packet);
    result
  }
}

impl Device for Queues {
  type RxToken<'a> = Rx;
  type TxToken<'a> = Tx<'a>;

  fn receive(&mut self, _: SmolInstant) -> Option<(Rx, Tx<'_>)> {
    let packet = self.rx.pop_front()?;
    Some((Rx(packet), Tx(&mut self.tx)))
  }

  fn transmit(&mut self, _: SmolInstant) -> Option<Tx<'_>> {
    Some(Tx(&mut self.tx))
  }

  fn capabilities(&self) -> DeviceCapabilities {
    let mut caps = DeviceCapabilities::default();
    caps.medium = Medium::Ip;
    caps.max_transmission_unit = MTU;
    caps
  }
}

/// The far end: a WireGuard server with a TCP source and sink behind it.
struct Peer {
  addr: SocketAddr,
  public: PublicKey,
  uploaded: Arc<AtomicU64>,
  /// The worker's UDP port, once its first datagram came.
  worker_port: Arc<AtomicU16>,
  stop: Arc<AtomicBool>,
  thread: Option<JoinHandle<()>>,
}

impl Peer {
  fn start(client: PublicKey, rtt: Duration, mbit: f64) -> Self {
    let secret = StaticSecret::from([7u8; 32]);
    let public = PublicKey::from(&secret);
    let tunn = Tunn::new(secret, client, None, None, 1, None);
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let addr = socket.local_addr().unwrap();
    let uploaded = Arc::new(AtomicU64::new(0));
    let worker_port = Arc::new(AtomicU16::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::spawn({
      let uploaded = uploaded.clone();
      let worker_port = worker_port.clone();
      let stop = stop.clone();
      move || serve(socket, tunn, rtt, mbit, &uploaded, &worker_port, &stop)
    });
    Self {
      addr,
      public,
      uploaded,
      worker_port,
      stop,
      thread: Some(thread),
    }
  }
}

impl Drop for Peer {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Relaxed);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

fn serve(
  socket: UdpSocket,
  mut tunn: Tunn,
  rtt: Duration,
  mbit: f64,
  uploaded: &AtomicU64,
  worker_port: &AtomicU16,
  stop: &AtomicBool,
) {
  let mut up = Pipe::new(rtt / 2, mbit);
  let mut down = Pipe::new(rtt / 2, mbit);
  let mut device = Queues::default();
  let mut iface = Interface::new(
    IfaceConfig::new(HardwareAddress::Ip),
    &mut device,
    SmolInstant::now(),
  );
  iface.update_ip_addrs(|addrs| {
    addrs
      .push(IpCidr::new(IpAddress::Ipv4(PEER_IP), 24))
      .unwrap();
  });
  let mut sockets = SocketSet::new(vec![]);
  let mut listen = |port| {
    let mut socket = TcpSocket::new(
      SocketBuffer::new(vec![0; PEER_TCP_BUF]),
      SocketBuffer::new(vec![0; PEER_TCP_BUF]),
    );
    socket.listen(port).unwrap();
    sockets.add(socket)
  };
  let source = listen(DOWNLOAD_PORT);
  let sink = listen(UPLOAD_PORT);
  let zeros = vec![0u8; 256 * 1024];
  let mut datagram = vec![0u8; 65536];
  let mut out = vec![0u8; 65536];
  let mut worker = None;
  let mut timers = Instant::now();

  while !stop.load(Ordering::Relaxed) {
    let now = Instant::now();
    let mut busy = false;
    loop {
      match socket.recv_from(&mut datagram) {
        Ok((n, from)) => {
          busy = true;
          worker = Some(from);
          worker_port.store(from.port(), Ordering::Relaxed);
          up.push(now, datagram[..n].to_vec());
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
        Err(e) => panic!("peer recv failed: {e}"),
      }
    }
    while let Some(datagram) = up.pop(now) {
      busy = true;
      match tunn.decapsulate(None, &datagram, &mut out) {
        TunnResult::WriteToNetwork(reply) => {
          down.push(now, reply.to_vec());
          while let TunnResult::WriteToNetwork(queued) = tunn.decapsulate(None, &[], &mut out) {
            down.push(now, queued.to_vec());
          }
        }
        TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
          device.rx.push_back(packet.to_vec());
        }
        _ => {}
      }
    }

    iface.poll(SmolInstant::now(), &mut device, &mut sockets);
    let socket_out = sockets.get_mut::<TcpSocket>(source);
    if socket_out.can_send() {
      let _ = socket_out.send_slice(&zeros);
    }
    let socket_in = sockets.get_mut::<TcpSocket>(sink);
    while let Ok(n) = socket_in.recv(|data| (data.len(), data.len())) {
      if n == 0 {
        break;
      }
      uploaded.fetch_add(n as u64, Ordering::Relaxed);
    }
    iface.poll(SmolInstant::now(), &mut device, &mut sockets);

    while let Some(packet) = device.tx.pop_front() {
      if let TunnResult::WriteToNetwork(sealed) = tunn.encapsulate(&packet, &mut out) {
        down.push(now, sealed.to_vec());
      }
    }
    if timers.elapsed() >= Duration::from_millis(100) {
      if let TunnResult::WriteToNetwork(packet) = tunn.update_timers(&mut out) {
        down.push(now, packet.to_vec());
      }
      timers = now;
    }
    if let Some(worker) = worker {
      while let Some(datagram) = down.pop(Instant::now()) {
        busy = true;
        let _ = socket.send_to(&datagram, worker);
      }
    }
    if !busy {
      std::thread::sleep(Duration::from_micros(20));
    }
  }
}

fn worker_config(peer: &Peer, secret: &StaticSecret) -> WireGuardConfig {
  let b64 = base64::engine::general_purpose::STANDARD;
  WireGuardConfig {
    private_key: b64.encode(secret.to_bytes()),
    address: "10.0.0.2/24".to_string(),
    dns: None,
    mtu: None,
    peer_public_key: b64.encode(peer.public.as_bytes()),
    peer_endpoint: peer.addr.to_string(),
    allowed_ips: vec!["0.0.0.0/0".to_string()],
    persistent_keepalive: None,
    preshared_key: None,
    amnezia: None,
  }
}

/// The worker on a port of its own, stopped on drop.
struct Worker {
  port: u16,
  stop: Option<tokio::sync::oneshot::Sender<()>>,
  thread: Option<JoinHandle<()>>,
}

impl Worker {
  fn start(config: WireGuardConfig) -> Self {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
      .unwrap()
      .local_addr()
      .unwrap()
      .port();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let thread = std::thread::spawn(move || {
      let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
      runtime.block_on(async move {
        tokio::select! {
          result = WireGuardSocks5Server::new(config, port).run("throughput-bench".to_string(), None) => {
            eprintln!("worker stopped: {result:?}");
          }
          _ = stopped => {}
        }
      });
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
      assert!(Instant::now() < deadline, "the worker did not start");
      std::thread::sleep(Duration::from_millis(20));
    }
    Self {
      port,
      stop: Some(stop),
      thread: Some(thread),
    }
  }

  fn connect(&self, dest: SocketAddrV4) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
    stream
      .set_read_timeout(Some(Duration::from_secs(10)))
      .unwrap();
    stream
      .set_write_timeout(Some(Duration::from_secs(10)))
      .unwrap();
    let mut reply = [0u8; 10];
    stream.write_all(&[5, 1, 0]).unwrap();
    stream.read_exact(&mut reply[..2]).unwrap();
    let [a, b, c, d] = dest.ip().octets();
    let [hi, lo] = dest.port().to_be_bytes();
    stream.write_all(&[5, 1, 0, 1, a, b, c, d, hi, lo]).unwrap();
    stream.read_exact(&mut reply).unwrap();
    assert_eq!(reply[1], 0, "SOCKS5 CONNECT refused");
    stream
  }
}

impl Drop for Worker {
  fn drop(&mut self) {
    if let Some(stop) = self.stop.take() {
      let _ = stop.send(());
    }
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

fn mbit(bytes: u64, elapsed: Duration) -> f64 {
  bytes as f64 * 8.0 / elapsed.as_secs_f64() / 1e6
}

fn download(worker: &Worker, source: SocketAddrV4) -> f64 {
  let mut stream = worker.connect(source);
  let mut buf = vec![0u8; 256 * 1024];
  let start = Instant::now();
  while start.elapsed() < WARMUP {
    assert!(stream.read(&mut buf).unwrap() > 0);
  }
  let measured = Instant::now();
  let mut bytes = 0;
  while measured.elapsed() < MEASURE {
    let n = stream.read(&mut buf).unwrap();
    assert!(n > 0);
    bytes += n as u64;
  }
  mbit(bytes, measured.elapsed())
}

fn upload(worker: &Worker, peer: &Peer) -> f64 {
  let mut stream = worker.connect(SocketAddrV4::new(PEER_IP, UPLOAD_PORT));
  let chunk = vec![0u8; 64 * 1024];
  let start = Instant::now();
  while start.elapsed() < WARMUP {
    stream.write_all(&chunk).unwrap();
  }
  let measured = Instant::now();
  let before = peer.uploaded.load(Ordering::Relaxed);
  while measured.elapsed() < MEASURE {
    stream.write_all(&chunk).unwrap();
  }
  mbit(
    peer.uploaded.load(Ordering::Relaxed) - before,
    measured.elapsed(),
  )
}

/// Datagrams the kernel dropped at the UDP socket on `port` because its
/// receive buffer was full. Linux only.
fn udp_drops(port: u16) -> Option<u64> {
  let table = std::fs::read_to_string("/proc/net/udp").ok()?;
  let port = format!(":{port:04X}");
  table.lines().skip(1).find_map(|line| {
    let fields: Vec<&str> = line.split_whitespace().collect();
    fields
      .get(1)
      .filter(|local| local.ends_with(&port))
      .and_then(|_| fields.last()?.parse().ok())
  })
}

fn drops(port: u16) -> String {
  udp_drops(port).map_or("-".to_string(), |n| n.to_string())
}

#[test]
#[ignore = "measures for about a minute; run by hand with --ignored --nocapture"]
fn tunnel_throughput() {
  const LINK_MBIT: f64 = 1000.0;
  for rtt_ms in [0, 50, 100, 200] {
    let secret = StaticSecret::from([3u8; 32]);
    let peer = Peer::start(
      PublicKey::from(&secret),
      Duration::from_millis(rtt_ms),
      LINK_MBIT,
    );
    let worker = Worker::start(worker_config(&peer, &secret));
    let down = download(&worker, SocketAddrV4::new(PEER_IP, DOWNLOAD_PORT));
    let up = upload(&worker, &peer);
    println!(
      "rtt={rtt_ms}ms link={LINK_MBIT}Mbit/s download={down:.1}Mbit/s upload={up:.1}Mbit/s worker_udp_drops={} peer_udp_drops={}",
      drops(peer.worker_port.load(Ordering::Relaxed)),
      drops(peer.addr.port()),
    );
  }
}
