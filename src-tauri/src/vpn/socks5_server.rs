use super::config::{VpnError, WireGuardConfig};
use super::wire::{handshake, new_tunnel, PeerLink};
use boringtun::noise::{Tunn, TunnResult};
use smoltcp::iface::{Config as IfaceConfig, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::dns;
use smoltcp::socket::tcp::{Socket as TcpSocket, SocketBuffer};
use smoltcp::socket::udp;
use smoltcp::time::Instant as SmolInstant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address};
use std::collections::VecDeque;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};

/// One connection moves at most a window per round trip, and the receive
/// buffer is the window: 64 KiB held a download at about 5 Mbit/s over a
/// 100 ms tunnel, 1 MiB allows about 80 Mbit/s. Each TCP connection holds
/// both buffers: 1.25 MiB.
const SMOLTCP_TCP_RX_BUF: usize = 1024 * 1024;
const SMOLTCP_TCP_TX_BUF: usize = 256 * 1024;
const SMOLTCP_UDP_BUF: usize = 65536;

/// How often boringtun's timers run: handshake renewal, keepalives.
const WG_TIMER_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// How long the relay loop waits before its next pass. A pass that moved
/// nothing doubles the wait, from 1 ms up to 8 ms, so an idle tunnel wakes
/// about 125 times a second instead of about 1000; any activity drops it back
/// to 1 ms. A datagram from the peer or a new SOCKS5 connection ends the wait
/// at once. Data from the browser does not, so the cap is also the most an
/// idle tunnel adds to the first request after a pause.
#[derive(Debug)]
struct IdleBackoff {
  wait_ms: u64,
}

impl IdleBackoff {
  const MIN_MS: u64 = 1;
  const MAX_MS: u64 = 8;

  fn new() -> Self {
    Self {
      wait_ms: Self::MIN_MS,
    }
  }

  /// The wait after a pass. `active` is whether the pass moved bytes,
  /// packets or connection state; `smoltcp_due` is when smoltcp next needs a
  /// poll (a retransmit, a DNS retry), which the wait never overshoots.
  fn next_wait(
    &mut self,
    active: bool,
    smoltcp_due: Option<std::time::Duration>,
  ) -> std::time::Duration {
    self.wait_ms = if active {
      Self::MIN_MS
    } else {
      (self.wait_ms * 2).min(Self::MAX_MS)
    };
    let wait = std::time::Duration::from_millis(self.wait_ms);
    smoltcp_due
      .map_or(wait, |due| wait.min(due))
      .max(std::time::Duration::from_millis(Self::MIN_MS))
  }
}

/// Where a UDP datagram of a SOCKS5 client goes.
#[derive(Debug, PartialEq, Eq)]
enum UdpTarget {
  Address(IpEndpoint),
  /// Resolved through the tunnel, never on the host.
  Name(String, u16),
}

/// Parse an RFC 1928 §7 UDP request header. Returns the destination and the
/// payload offset, or None if malformed or fragmented.
fn parse_udp_datagram(buf: &[u8]) -> Option<(UdpTarget, usize)> {
  if buf.len() < 4 || buf[2] != 0 {
    // too short, or FRAG != 0 (fragmentation unsupported)
    return None;
  }
  match buf[3] {
    0x01 => {
      if buf.len() < 10 {
        return None;
      }
      let ip = Ipv4Address::new(buf[4], buf[5], buf[6], buf[7]);
      let port = u16::from_be_bytes([buf[8], buf[9]]);
      Some((
        UdpTarget::Address(IpEndpoint::new(IpAddress::Ipv4(ip), port)),
        10,
      ))
    }
    0x04 => {
      if buf.len() < 22 {
        return None;
      }
      let mut o = [0u8; 16];
      o.copy_from_slice(&buf[4..20]);
      let ip = smoltcp::wire::Ipv6Address::from(o);
      let port = u16::from_be_bytes([buf[20], buf[21]]);
      Some((
        UdpTarget::Address(IpEndpoint::new(IpAddress::Ipv6(ip), port)),
        22,
      ))
    }
    0x03 => {
      let end = 5 + *buf.get(4)? as usize;
      let name = std::str::from_utf8(buf.get(5..end)?).ok()?;
      let port = u16::from_be_bytes(buf.get(end..end + 2)?.try_into().ok()?);
      Some((UdpTarget::Name(name.to_string(), port), end + 2))
    }
    _ => None,
  }
}

/// The address families the tunnel carries.
#[derive(Clone, Copy)]
struct Families {
  ipv4: bool,
  ipv6: bool,
}

/// A name being resolved by the tunnel's DNS server. IPv4 is asked first when
/// the tunnel carries it (the well-tested path), and the other family once
/// when the name has no record of the first.
struct Lookup {
  query: dns::QueryHandle,
  domain: String,
  want_ipv6: bool,
  fell_back: bool,
}

enum LookupState {
  Pending,
  Resolved(IpAddress),
  Failed,
}

impl Lookup {
  fn start(
    dns_socket: &mut dns::Socket,
    context: &mut smoltcp::iface::Context,
    domain: String,
    families: Families,
  ) -> Result<Self, dns::StartQueryError> {
    let want_ipv6 = !families.ipv4;
    Ok(Self {
      query: Self::ask(dns_socket, context, &domain, want_ipv6)?,
      domain,
      want_ipv6,
      fell_back: false,
    })
  }

  fn ask(
    dns_socket: &mut dns::Socket,
    context: &mut smoltcp::iface::Context,
    domain: &str,
    want_ipv6: bool,
  ) -> Result<dns::QueryHandle, dns::StartQueryError> {
    let qtype = if want_ipv6 {
      smoltcp::wire::DnsQueryType::Aaaa
    } else {
      smoltcp::wire::DnsQueryType::A
    };
    dns_socket.start_query(context, domain, qtype)
  }

  /// After `Resolved` or `Failed` the query is gone and must not be polled or
  /// cancelled.
  fn poll(
    &mut self,
    dns_socket: &mut dns::Socket,
    context: &mut smoltcp::iface::Context,
    families: Families,
  ) -> LookupState {
    let found = match dns_socket.get_query_result(self.query) {
      Err(dns::GetQueryResultError::Pending) => return LookupState::Pending,
      Err(_) => None,
      Ok(addresses) => addresses.iter().copied().find(|address| {
        matches!(
          (address, self.want_ipv6),
          (IpAddress::Ipv4(_), false) | (IpAddress::Ipv6(_), true)
        )
      }),
    };
    if let Some(address) = found {
      return LookupState::Resolved(address);
    }
    let other_ipv6 = !self.want_ipv6;
    let other_supported = if other_ipv6 {
      families.ipv6
    } else {
      families.ipv4
    };
    if self.fell_back || !other_supported {
      return LookupState::Failed;
    }
    match Self::ask(dns_socket, context, &self.domain, other_ipv6) {
      Ok(query) => {
        self.query = query;
        self.want_ipv6 = other_ipv6;
        self.fell_back = true;
        LookupState::Pending
      }
      Err(_) => LookupState::Failed,
    }
  }
}

/// Names one UDP association may use.
const MAX_UDP_NAMES: usize = 8;
/// Datagrams held for a name while it resolves; the client sends lost ones
/// again.
const MAX_WAITING_DATAGRAMS: usize = 8;

/// A name a UDP association sends to. Its address stays the same for as long
/// as the association lives.
struct UdpName {
  domain: String,
  state: UdpNameState,
}

enum UdpNameState {
  Resolving {
    lookup: Lookup,
    waiting: Vec<(u16, Vec<u8>)>,
  },
  Resolved(IpAddress),
}

/// Wrap a tunnel-received datagram in an RFC 1928 §7 UDP reply header naming
/// `src` as the origin, for delivery back to the browser's relay socket.
fn build_udp_datagram(src: IpEndpoint, payload: &[u8]) -> Vec<u8> {
  let mut out = vec![0x00, 0x00, 0x00]; // RSV(2) + FRAG(0)
  match src.addr {
    IpAddress::Ipv4(v4) => {
      out.push(0x01);
      out.extend_from_slice(&v4.octets());
    }
    IpAddress::Ipv6(v6) => {
      out.push(0x04);
      out.extend_from_slice(&v6.octets());
    }
  }
  out.extend_from_slice(&src.port.to_be_bytes());
  out.extend_from_slice(payload);
  out
}

struct WgDevice {
  tunn: Arc<Mutex<Box<Tunn>>>,
  link: PeerLink,
  /// A second handle on the link's socket that tokio watches, so a datagram
  /// from the peer ends the relay loop's wait.
  readable: tokio::net::UdpSocket,
  rx_queue: VecDeque<Vec<u8>>,
  tx_queue: VecDeque<Vec<u8>>,
  /// Where boringtun writes; packets leave it at once.
  scratch: Vec<u8>,
}

impl WgDevice {
  /// Takes the link after the handshake. Needs a tokio runtime.
  fn new(link: PeerLink, tunn: Box<Tunn>) -> Result<Self, VpnError> {
    link
      .socket()
      .set_nonblocking(true)
      .map_err(|e| VpnError::Connection(format!("Failed to set non-blocking: {e}")))?;
    let readable = link
      .socket()
      .try_clone()
      .and_then(tokio::net::UdpSocket::from_std)
      .map_err(|e| VpnError::Connection(format!("Failed to watch the UDP socket: {e}")))?;
    Ok(Self {
      tunn: Arc::new(Mutex::new(tunn)),
      link,
      readable,
      rx_queue: VecDeque::new(),
      tx_queue: VecDeque::new(),
      scratch: vec![0u8; 2048],
    })
  }

  /// Decrypt every datagram the peer sent. Returns how many arrived.
  fn pump_wg_to_rx(&mut self) -> usize {
    let mut recv_buf = [0u8; 2048];
    let mut received = 0;
    loop {
      // Reading through `readable` clears its readiness once the socket is
      // empty, so the next wait sleeps until a new datagram comes.
      let link = &mut self.link;
      let buf = &mut recv_buf[..];
      match self
        .readable
        .try_io(tokio::io::Interest::READABLE, move || link.recv(buf))
      {
        Ok(Some(packet)) => {
          received += 1;
          let mut tunn = self.tunn.lock().unwrap();
          let result = tunn.decapsulate(None, &packet, &mut self.scratch);
          match result {
            TunnResult::WriteToTunnelV4(data, _) | TunnResult::WriteToTunnelV6(data, _) => {
              self.rx_queue.push_back(data.to_vec());
            }
            TunnResult::WriteToNetwork(response) => {
              let _ = self.link.send(response);
            }
            _ => {}
          }
        }
        Ok(None) => received += 1,
        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
        Err(_) => break,
      }
    }
    received
  }

  /// Encrypt and send what smoltcp queued. Returns how many packets.
  fn flush_tx_queue(&mut self) -> usize {
    let mut sent = 0;
    while let Some(ip_packet) = self.tx_queue.pop_front() {
      sent += 1;
      let mut tunn = self.tunn.lock().unwrap();
      let result = tunn.encapsulate(&ip_packet, &mut self.scratch);
      match result {
        TunnResult::WriteToNetwork(packet) => {
          if let Err(e) = self.link.send(packet) {
            crate::proxy_server::warn_throttled(&format!("WireGuard UDP send failed err=\"{e}\""));
          }
        }
        TunnResult::Done => {
          // boringtun has nothing to send right now (e.g. handshake not yet
          // complete); silently drop. smoltcp will retransmit.
        }
        TunnResult::Err(e) => {
          crate::proxy_server::warn_throttled(&format!(
            "WireGuard encapsulate failed err=\"{e:?}\""
          ));
        }
        TunnResult::WriteToTunnelV4(_, _) | TunnResult::WriteToTunnelV6(_, _) => {
          crate::proxy_server::warn_throttled(
            "WireGuard encapsulate returned WriteToTunnel; unexpected, packet dropped",
          );
        }
      }
    }
    sent
  }

  fn tick_timers(&mut self) {
    let mut tunn = self.tunn.lock().unwrap();
    let result = tunn.update_timers(&mut self.scratch);
    if let TunnResult::WriteToNetwork(packet) = result {
      let _ = self.link.send(packet);
    }
  }
}

struct WgRxToken {
  data: Vec<u8>,
}

impl RxToken for WgRxToken {
  fn consume<R, F>(self, f: F) -> R
  where
    F: FnOnce(&[u8]) -> R,
  {
    f(&self.data)
  }
}

struct WgTxToken<'a> {
  tx_queue: &'a mut VecDeque<Vec<u8>>,
}

impl<'a> TxToken for WgTxToken<'a> {
  fn consume<R, F>(self, len: usize, f: F) -> R
  where
    F: FnOnce(&mut [u8]) -> R,
  {
    let mut buf = vec![0u8; len];
    let result = f(&mut buf);
    self.tx_queue.push_back(buf);
    result
  }
}

impl Device for WgDevice {
  type RxToken<'a> = WgRxToken;
  type TxToken<'a> = WgTxToken<'a>;

  fn receive(&mut self, _timestamp: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
    if let Some(data) = self.rx_queue.pop_front() {
      Some((
        WgRxToken { data },
        WgTxToken {
          tx_queue: &mut self.tx_queue,
        },
      ))
    } else {
      None
    }
  }

  fn transmit(&mut self, _timestamp: SmolInstant) -> Option<Self::TxToken<'_>> {
    Some(WgTxToken {
      tx_queue: &mut self.tx_queue,
    })
  }

  fn capabilities(&self) -> DeviceCapabilities {
    let mut caps = DeviceCapabilities::default();
    caps.medium = Medium::Ip;
    caps.max_transmission_unit = 1420;
    caps
  }
}

fn parse_one_cidr(entry: &str) -> Result<(IpCidr, IpAddress), VpnError> {
  let parts: Vec<&str> = entry.split('/').collect();
  let ip_str = parts[0].trim();

  let ip: std::net::IpAddr = ip_str
    .parse()
    .map_err(|_| VpnError::InvalidWireGuard(format!("Invalid IP address: {ip_str}")))?;

  let prefix = if parts.len() > 1 {
    parts[1]
      .trim()
      .parse::<u8>()
      .map_err(|_| VpnError::InvalidWireGuard(format!("Invalid prefix length: {}", parts[1])))?
  } else if ip.is_ipv6() {
    128
  } else {
    32
  };

  match ip {
    std::net::IpAddr::V4(v4) => {
      let smol_ip = Ipv4Address::new(
        v4.octets()[0],
        v4.octets()[1],
        v4.octets()[2],
        v4.octets()[3],
      );
      Ok((
        IpCidr::new(IpAddress::Ipv4(smol_ip), prefix),
        IpAddress::Ipv4(smol_ip),
      ))
    }
    std::net::IpAddr::V6(v6) => {
      let smol_ip = smoltcp::wire::Ipv6Address::from(v6.octets());
      Ok((
        IpCidr::new(IpAddress::Ipv6(smol_ip), prefix),
        IpAddress::Ipv6(smol_ip),
      ))
    }
  }
}

/// Parse every address in a (comma-separated) WireGuard `Address` line. A
/// dual-stack config yields both the IPv4 and IPv6 entries so the tunnel
/// interface is addressed for each family it carries.
fn parse_cidr_addresses(addr: &str) -> Result<Vec<(IpCidr, IpAddress)>, VpnError> {
  let mut out = Vec::new();
  for entry in addr.split(',') {
    let entry = entry.trim();
    if entry.is_empty() {
      continue;
    }
    out.push(parse_one_cidr(entry)?);
  }
  if out.is_empty() {
    return Err(VpnError::InvalidWireGuard(format!(
      "No interface address in: {addr}"
    )));
  }
  Ok(out)
}

/// Convert a smoltcp `IpAddress` to a std `IpAddr`. Both smoltcp address types
/// are re-exports of `core::net`, so this is a straight variant map.
fn smol_to_std_ip(ip: IpAddress) -> std::net::IpAddr {
  match ip {
    IpAddress::Ipv4(v4) => std::net::IpAddr::V4(v4),
    IpAddress::Ipv6(v6) => std::net::IpAddr::V6(v6),
  }
}

pub struct WireGuardSocks5Server {
  config: WireGuardConfig,
  port: u16,
}

impl WireGuardSocks5Server {
  pub fn new(config: WireGuardConfig, port: u16) -> Self {
    Self { config, port }
  }

  pub async fn run(
    self,
    config_id: String,
    config_path: Option<std::path::PathBuf>,
  ) -> Result<(), VpnError> {
    let started = std::time::Instant::now();
    let mut link = PeerLink::connect(&self.config)?;
    let mut tunn = Box::new(new_tunnel(&self.config)?);
    // Five tries of five seconds: Docker's port forwarding and busy links
    // lose handshake packets.
    let handshake_attempts = handshake(&mut tunn, &mut link, 5, Duration::from_secs(5))?;

    let peer_addr = link.peer();
    let vpn_type = if link.is_amnezia() {
      "amneziawg"
    } else {
      "wireguard"
    };

    let local_addrs = parse_cidr_addresses(&self.config.address)?;
    let mut device = WgDevice::new(link, tunn)?;

    let iface_config = IfaceConfig::new(HardwareAddress::Ip);
    let mut iface = Interface::new(iface_config, &mut device, SmolInstant::now());
    iface.update_ip_addrs(|addrs| {
      for (cidr, _) in &local_addrs {
        let _ = addrs.push(*cidr);
      }
    });

    // Install a default route for every address family the tunnel carries.
    // WireGuard is a routed (Medium::Ip) link, so the gateway is nominal — there
    // is no L2/neighbor resolution; smoltcp only uses it to select the default
    // route and then hands the packet straight to the WgDevice. The gateway is
    // derived from the interface address (x.x.x.1 / …::1) purely for form.
    let has_ipv4 = local_addrs
      .iter()
      .any(|(_, ip)| matches!(ip, IpAddress::Ipv4(_)));
    let has_ipv6 = local_addrs
      .iter()
      .any(|(_, ip)| matches!(ip, IpAddress::Ipv6(_)));
    for (_, ip) in &local_addrs {
      match ip {
        IpAddress::Ipv4(v4) => {
          let o = v4.octets();
          let gw = Ipv4Address::new(o[0], o[1], o[2], 1);
          iface
            .routes_mut()
            .add_default_ipv4_route(gw)
            .map_err(|e| VpnError::Tunnel(format!("Failed to add default IPv4 route: {e}")))?;
        }
        IpAddress::Ipv6(v6) => {
          let mut o = v6.octets();
          o[14] = 0;
          o[15] = 1;
          let gw = smoltcp::wire::Ipv6Address::from(o);
          iface
            .routes_mut()
            .add_default_ipv6_route(gw)
            .map_err(|e| VpnError::Tunnel(format!("Failed to add default IPv6 route: {e}")))?;
        }
      }
    }

    let listener = TcpListener::bind(format!("127.0.0.1:{}", self.port))
      .await
      .map_err(|e| VpnError::Connection(format!("Failed to bind SOCKS5 listener: {e}")))?;

    let actual_port = listener
      .local_addr()
      .map_err(|e| VpnError::Connection(format!("Failed to get local addr: {e}")))?
      .port();

    // Update config with actual port and local_url. Prefer the explicit
    // config path the worker was started with — a case where
    // get_storage_dir() in the worker process resolved to a different
    // directory than in the parent (Qubes/sandboxed Linux), causing the
    // write-back to land in the wrong place and the parent to time out.
    let updated = match &config_path {
      Some(path) => crate::vpn_worker_storage::get_vpn_worker_config_from_path(path)
        .or_else(|| crate::vpn_worker_storage::get_vpn_worker_config(&config_id)),
      None => crate::vpn_worker_storage::get_vpn_worker_config(&config_id),
    };
    let vpn_id = updated
      .as_ref()
      .map_or_else(|| "-".to_string(), |wc| wc.vpn_id.clone());
    if let Some(mut wc) = updated {
      wc.local_port = Some(actual_port);
      wc.local_url = Some(format!("socks5://127.0.0.1:{}", actual_port));
      let result = match &config_path {
        Some(path) => crate::vpn_worker_storage::save_vpn_worker_config_to_path(&wc, path)
          .map_err(|e| e.to_string()),
        None => crate::vpn_worker_storage::save_vpn_worker_config(&wc).map_err(|e| e.to_string()),
      };
      if let Err(e) = result {
        log::error!(
          "Worker config write-back failed; the app will not see this port id={config_id} path={:?} err=\"{e}\"",
          config_path
        );
      }
    } else {
      log::error!(
        "Worker config write-back skipped: config not found id={config_id} path={:?}",
        config_path
      );
    }

    log::info!(
      "Worker started kind=vpn id={config_id} pid={} listen=127.0.0.1:{actual_port} vpn={vpn_id} vpn_type={vpn_type} peer={peer_addr} handshake_attempts={handshake_attempts} elapsed_ms={}",
      std::process::id(),
      started.elapsed().as_millis()
    );

    // DNS resolution for domain-name CONNECT requests must go THROUGH the tunnel, never
    // the host resolver (which would leak the query to the local network — the
    // whole point of the VPN). Resolve via the WireGuard config's DNS server
    // (default 1.1.1.1, still routed through the tunnel). `dns_servers` must
    // outlive `sockets` since the socket borrows it, so declare it first.
    let dns_servers = [self
      .config
      .dns
      .as_deref()
      .and_then(|s| s.trim().parse::<std::net::Ipv4Addr>().ok())
      .map(|v4| {
        let o = v4.octets();
        IpAddress::Ipv4(Ipv4Address::new(o[0], o[1], o[2], o[3]))
      })
      .unwrap_or_else(|| IpAddress::Ipv4(Ipv4Address::new(1, 1, 1, 1)))];

    let mut sockets = SocketSet::new(vec![]);

    // Single DNS socket shared by all connections; queries are driven through
    // the tunnel by iface.poll like every other socket. Build the query storage
    // without vec![None; N] since DnsQuery isn't Clone.
    let dns_queries: Vec<Option<dns::DnsQuery>> = (0..64).map(|_| None).collect();
    let dns_socket = dns::Socket::new(&dns_servers, dns_queries);
    let dns_handle = sockets.add(dns_socket);

    // A live SOCKS5 UDP ASSOCIATE: the loopback relay socket the browser sends
    // datagrams to, and the browser's learned source address. The tunnel-side
    // smoltcp UDP socket lives in `sockets`, keyed by the connection's
    // (repurposed) `smol_handle`.
    struct UdpAssoc {
      relay: UdpSocket,
      client_addr: Option<SocketAddr>,
      names: Vec<UdpName>,
    }

    // An in-flight through-tunnel DNS resolution for a domain-name CONNECT.
    struct PendingDns {
      lookup: Lookup,
      port: u16,
    }

    let families = Families {
      ipv4: has_ipv4,
      ipv6: has_ipv6,
    };

    struct Connection {
      smol_handle: SocketHandle,
      tcp_stream: TcpStream,
      socks_done: bool,
      connecting: bool,
      greeting_done: bool,
      read_buf: Vec<u8>,
      dest_addr: Option<SocketAddr>,
      udp: Option<UdpAssoc>,
      pending_dns: Option<PendingDns>,
    }

    let mut connections: Vec<Connection> = Vec::new();
    let mut idle = IdleBackoff::new();
    let mut last_timer_tick = std::time::Instant::now();
    let mut accepted: Option<TcpStream> = None;

    loop {
      // Whether this pass moved bytes, packets or connection state. A pass
      // that did not lets the loop sleep longer.
      let mut active = false;

      // A SOCKS5 connection the wait below accepted.
      if let Some(stream) = accepted.take() {
        active = true;
        let tcp_rx = SocketBuffer::new(vec![0u8; SMOLTCP_TCP_RX_BUF]);
        let tcp_tx = SocketBuffer::new(vec![0u8; SMOLTCP_TCP_TX_BUF]);
        let tcp_socket = TcpSocket::new(tcp_rx, tcp_tx);
        let handle = sockets.add(tcp_socket);

        connections.push(Connection {
          smol_handle: handle,
          tcp_stream: stream,
          socks_done: false,
          connecting: false,
          greeting_done: false,
          read_buf: Vec::new(),
          dest_addr: None,
          udp: None,
          pending_dns: None,
        });
      }

      // Pump WireGuard packets into smoltcp rx queue
      if device.pump_wg_to_rx() > 0 {
        active = true;
      }

      // Poll the smoltcp interface
      let timestamp = SmolInstant::now();
      if iface.poll(timestamp, &mut device, &mut sockets) == PollResult::SocketStateChanged {
        active = true;
      }

      // Flush encrypted packets out through WireGuard
      if device.flush_tx_queue() > 0 {
        active = true;
      }

      // Process each connection
      let mut completed = Vec::new();
      for (idx, conn) in connections.iter_mut().enumerate() {
        if let Some(mut pending) = conn.pending_dns.take() {
          // A through-tunnel DNS resolution is in flight for this connection.
          let state = pending.lookup.poll(
            sockets.get_mut::<dns::Socket>(dns_handle),
            iface.context(),
            families,
          );
          match state {
            LookupState::Pending => {
              // Still resolving; put it back and check again next poll.
              conn.pending_dns = Some(pending);
            }
            LookupState::Resolved(ip) => {
              active = true;
              conn.dest_addr = Some(SocketAddr::new(smol_to_std_ip(ip), pending.port));
              let socket = sockets.get_mut::<TcpSocket>(conn.smol_handle);
              let local_port = 10000 + (rand::random::<u16>() % 50000);
              if socket
                .connect(iface.context(), (ip, pending.port), local_port)
                .is_err()
              {
                let _ = conn
                  .tcp_stream
                  .try_write(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                completed.push(idx);
                continue;
              }
              conn.connecting = true;
            }
            LookupState::Failed => {
              active = true;
              let _ = conn
                .tcp_stream
                .try_write(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
              completed.push(idx);
              continue;
            }
          }
        } else if conn.connecting {
          let socket = sockets.get_mut::<TcpSocket>(conn.smol_handle);
          if socket.may_send() {
            active = true;
            let _ = conn.tcp_stream.try_write(&[
              0x05,
              0x00,
              0x00,
              0x01,
              127,
              0,
              0,
              1,
              (actual_port >> 8) as u8,
              (actual_port & 0xff) as u8,
            ]);
            conn.connecting = false;
            conn.socks_done = true;
          } else if !socket.is_open() {
            let _ = conn
              .tcp_stream
              .try_write(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
            completed.push(idx);
          }
        } else if !conn.socks_done {
          // Handle SOCKS5 handshake
          let mut buf = [0u8; 512];
          match conn.tcp_stream.try_read(&mut buf) {
            Ok(0) => {
              completed.push(idx);
              continue;
            }
            Ok(n) => {
              active = true;
              conn.read_buf.extend_from_slice(&buf[..n]);
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => {
              completed.push(idx);
              continue;
            }
          }

          if !conn.greeting_done && conn.read_buf.len() >= 3 {
            // SOCKS5 greeting: version, nmethods, methods
            if conn.read_buf[0] != 0x05 {
              completed.push(idx);
              continue;
            }
            let nmethods = conn.read_buf[1] as usize;
            if conn.read_buf.len() < 2 + nmethods {
              continue;
            }
            // Reply: no auth required
            if conn.tcp_stream.try_write(&[0x05, 0x00]).is_err() {
              completed.push(idx);
              continue;
            }
            conn.read_buf.drain(..2 + nmethods);
            conn.greeting_done = true;
          }

          if conn.greeting_done && conn.dest_addr.is_none() && conn.read_buf.len() >= 10 {
            // SOCKS5 request: CONNECT (0x01) or UDP ASSOCIATE (0x03)
            if conn.read_buf[0] != 0x05 {
              completed.push(idx);
              continue;
            }
            let cmd = conn.read_buf[1];
            if cmd != 0x01 && cmd != 0x03 {
              // command not supported
              let _ = conn
                .tcp_stream
                .try_write(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
              completed.push(idx);
              continue;
            }

            let (addr, addr_len) = match conn.read_buf[3] {
              0x01 => {
                // IPv4
                if conn.read_buf.len() < 10 {
                  continue;
                }
                let ip = std::net::Ipv4Addr::new(
                  conn.read_buf[4],
                  conn.read_buf[5],
                  conn.read_buf[6],
                  conn.read_buf[7],
                );
                let port = u16::from_be_bytes([conn.read_buf[8], conn.read_buf[9]]);
                (SocketAddr::new(std::net::IpAddr::V4(ip), port), 10)
              }
              0x03 => {
                // Domain name
                let domain_len = conn.read_buf[4] as usize;
                let needed = 4 + 1 + domain_len + 2;
                if conn.read_buf.len() < needed {
                  continue;
                }
                let domain = String::from_utf8_lossy(&conn.read_buf[5..5 + domain_len]).to_string();
                let port_start = 5 + domain_len;
                let port =
                  u16::from_be_bytes([conn.read_buf[port_start], conn.read_buf[port_start + 1]]);
                if cmd == 0x03 {
                  // UDP ASSOCIATE ignores the DST address (the relay learns the
                  // client's source from its first datagram), so no resolution
                  // is needed — never resolve it on the host.
                  (
                    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), port),
                    needed,
                  )
                } else {
                  // TCP CONNECT: resolve the domain THROUGH THE TUNNEL via the
                  // config DNS server, never the host resolver (which would leak
                  // the query onto the local network). Start an async query and
                  // defer the connection until it resolves.
                  conn.read_buf.drain(..needed);
                  let dns_sock = sockets.get_mut::<dns::Socket>(dns_handle);
                  match Lookup::start(dns_sock, iface.context(), domain, families) {
                    Ok(lookup) => conn.pending_dns = Some(PendingDns { lookup, port }),
                    Err(e) => {
                      crate::proxy_server::warn_throttled(&format!(
                        "Tunnel DNS query start failed err=\"{e:?}\""
                      ));
                      let _ = conn
                        .tcp_stream
                        .try_write(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                      completed.push(idx);
                    }
                  }
                  continue;
                }
              }
              0x04 => {
                // IPv6-literal CONNECT. Route it through the tunnel when the
                // tunnel carries IPv6; otherwise it can never be reached (no
                // IPv6 address/route), so fail fast with "host unreachable"
                // rather than letting the smoltcp socket sit in SynSent until it
                // times out (a visible hang).
                if conn.read_buf.len() < 22 {
                  continue;
                }
                if !has_ipv6 {
                  let _ = conn
                    .tcp_stream
                    .try_write(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                  completed.push(idx);
                  continue;
                }
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&conn.read_buf[4..20]);
                let ip = std::net::Ipv6Addr::from(octets);
                let port = u16::from_be_bytes([conn.read_buf[20], conn.read_buf[21]]);
                (SocketAddr::new(std::net::IpAddr::V6(ip), port), 22)
              }
              _ => {
                completed.push(idx);
                continue;
              }
            };

            conn.read_buf.drain(..addr_len);

            if cmd == 0x03 {
              // === SOCKS5 UDP ASSOCIATE ===
              // The request's DST is the client's intended source (typically
              // 0.0.0.0:0) and is ignored — the browser's relay source is
              // learned from its first datagram. Bind a loopback relay socket
              // the browser sends to, plus a smoltcp UDP socket that egresses
              // through the WireGuard tunnel on the interface IP.
              let relay = match UdpSocket::bind("127.0.0.1:0") {
                Ok(s) => s,
                Err(_) => {
                  let _ = conn
                    .tcp_stream
                    .try_write(&[0x05, 0x01, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                  completed.push(idx);
                  continue;
                }
              };
              let _ = relay.set_nonblocking(true);
              let relay_port = relay.local_addr().map(|a| a.port()).unwrap_or(0);

              // Reply with the relay endpoint (127.0.0.1:relay_port).
              if conn
                .tcp_stream
                .try_write(&[
                  0x05,
                  0x00,
                  0x00,
                  0x01,
                  127,
                  0,
                  0,
                  1,
                  (relay_port >> 8) as u8,
                  (relay_port & 0xff) as u8,
                ])
                .is_err()
              {
                completed.push(idx);
                continue;
              }

              let udp_rx = udp::PacketBuffer::new(
                vec![udp::PacketMetadata::EMPTY; 32],
                vec![0u8; SMOLTCP_UDP_BUF],
              );
              let udp_tx = udp::PacketBuffer::new(
                vec![udp::PacketMetadata::EMPTY; 32],
                vec![0u8; SMOLTCP_UDP_BUF],
              );
              let mut udp_socket = udp::Socket::new(udp_rx, udp_tx);
              let local_port = 20000 + (rand::random::<u16>() % 40000);
              if udp_socket.bind(local_port).is_err() {
                completed.push(idx);
                continue;
              }

              // Swap this connection's unused TCP socket for the UDP socket;
              // `smol_handle` now keys the UDP socket, so teardown is unchanged.
              sockets.remove(conn.smol_handle);
              conn.smol_handle = sockets.add(udp_socket);
              conn.udp = Some(UdpAssoc {
                relay,
                client_addr: None,
                names: Vec::new(),
              });
              conn.socks_done = true;
              continue;
            }

            conn.dest_addr = Some(addr);

            // Open smoltcp TCP socket to the destination
            let socket = sockets.get_mut::<TcpSocket>(conn.smol_handle);
            let smol_addr = match addr.ip() {
              std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                IpAddress::Ipv4(Ipv4Address::new(o[0], o[1], o[2], o[3]))
              }
              std::net::IpAddr::V6(v6) => {
                IpAddress::Ipv6(smoltcp::wire::Ipv6Address::from(v6.octets()))
              }
            };

            let local_port = 10000 + (rand::random::<u16>() % 50000);
            if socket
              .connect(iface.context(), (smol_addr, addr.port()), local_port)
              .is_err()
            {
              let _ = conn
                .tcp_stream
                .try_write(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
              completed.push(idx);
              continue;
            }

            conn.connecting = true;
          }
        } else if conn.udp.is_some() {
          // === UDP ASSOCIATE relay ===
          // The association lives only while the TCP control connection is
          // open (RFC 1928 §6); tear down when the browser closes it.
          let mut probe = [0u8; 1];
          match conn.tcp_stream.try_read(&mut probe) {
            Ok(0) => {
              completed.push(idx);
              continue;
            }
            Ok(_) => {} // ignore any data on the control channel
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => {
              completed.push(idx);
              continue;
            }
          }

          let handle = conn.smol_handle;
          let Some(udp) = conn.udp.as_mut() else {
            continue;
          };

          // Names that resolved since the last pass: send what waited.
          udp.names.retain_mut(|name| {
            let UdpNameState::Resolving { lookup, waiting } = &mut name.state else {
              return true;
            };
            let dns_socket = sockets.get_mut::<dns::Socket>(dns_handle);
            match lookup.poll(dns_socket, iface.context(), families) {
              LookupState::Pending => true,
              LookupState::Failed => {
                active = true;
                false
              }
              LookupState::Resolved(ip) => {
                active = true;
                let socket = sockets.get_mut::<udp::Socket>(handle);
                for (port, payload) in waiting.drain(..) {
                  let _ = socket.send_slice(&payload, IpEndpoint::new(ip, port));
                }
                name.state = UdpNameState::Resolved(ip);
                true
              }
            }
          });

          // Browser → tunnel: strip the §7 header and forward the payload.
          let mut dbuf = [0u8; SMOLTCP_UDP_BUF];
          loop {
            match udp.relay.recv_from(&mut dbuf) {
              Ok((n, src)) => {
                active = true;
                udp.client_addr = Some(src);
                if let Some((target, off)) = parse_udp_datagram(&dbuf[..n]) {
                  let dst = match target {
                    UdpTarget::Address(address) => address,
                    UdpTarget::Name(domain, port) => {
                      let known = udp.names.iter_mut().find(|name| name.domain == domain);
                      match known.map(|name| &mut name.state) {
                        Some(UdpNameState::Resolved(ip)) => IpEndpoint::new(*ip, port),
                        Some(UdpNameState::Resolving { waiting, .. }) => {
                          if waiting.len() < MAX_WAITING_DATAGRAMS {
                            waiting.push((port, dbuf[off..n].to_vec()));
                          }
                          continue;
                        }
                        None => {
                          if udp.names.len() < MAX_UDP_NAMES {
                            let dns_socket = sockets.get_mut::<dns::Socket>(dns_handle);
                            let lookup =
                              Lookup::start(dns_socket, iface.context(), domain.clone(), families);
                            match lookup {
                              Ok(lookup) => udp.names.push(UdpName {
                                domain,
                                state: UdpNameState::Resolving {
                                  lookup,
                                  waiting: vec![(port, dbuf[off..n].to_vec())],
                                },
                              }),
                              Err(e) => crate::proxy_server::warn_throttled(&format!(
                                "Tunnel DNS query start failed err=\"{e:?}\""
                              )),
                            }
                          }
                          continue;
                        }
                      }
                    }
                  };
                  let socket = sockets.get_mut::<udp::Socket>(handle);
                  if socket.can_send() {
                    let _ = socket.send_slice(&dbuf[off..n], dst);
                  }
                }
              }
              Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
              Err(_) => break,
            }
          }

          // Tunnel → browser: wrap each datagram in a §7 header and relay back.
          loop {
            let socket = sockets.get_mut::<udp::Socket>(handle);
            if !socket.can_recv() {
              break;
            }
            let (payload, src) = match socket.recv() {
              Ok((data, meta)) => (data.to_vec(), meta.endpoint),
              Err(_) => break,
            };
            active = true;
            if let Some(client) = udp.client_addr {
              let resp = build_udp_datagram(src, &payload);
              let _ = udp.relay.send_to(&resp, client);
            }
          }
        } else {
          // Data relay between SOCKS5 client and smoltcp socket. Bytes move
          // only as far as the other side takes them: what smoltcp has no
          // room for stays in the client socket, and what the client cannot
          // take yet stays in smoltcp, so a full buffer never drops data.
          let socket = sockets.get_mut::<TcpSocket>(conn.smol_handle);

          // Client → smoltcp, read straight into smoltcp's free space.
          if socket.can_send() {
            let read = socket.send(|free| {
              if free.is_empty() {
                return (0, Err(std::io::ErrorKind::WouldBlock.into()));
              }
              match conn.tcp_stream.try_read(free) {
                Ok(n) => (n, Ok(n)),
                Err(e) => (0, Err(e)),
              }
            });
            match read {
              Ok(Ok(0)) => {
                socket.close();
                completed.push(idx);
                continue;
              }
              Ok(Ok(_)) => active = true,
              Ok(Err(ref e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
              Ok(Err(_)) | Err(_) => {
                socket.close();
                completed.push(idx);
                continue;
              }
            }
          }

          // smoltcp → Client: dequeue only what the client socket took. Two
          // rounds cover a receive buffer that wraps around.
          let mut write_failed = false;
          for _ in 0..2 {
            if !socket.can_recv() {
              break;
            }
            let written = socket.recv(|data| match conn.tcp_stream.try_write(data) {
              Ok(n) => (n, Ok(n)),
              Err(e) => (0, Err(e)),
            });
            match written {
              Ok(Ok(0)) => break,
              Ok(Ok(_)) => active = true,
              Ok(Err(ref e)) if e.kind() == std::io::ErrorKind::WouldBlock => break,
              Ok(Err(_)) => {
                write_failed = true;
                break;
              }
              Err(_) => break,
            }
          }
          if write_failed {
            socket.close();
            completed.push(idx);
            continue;
          }

          // Check if smoltcp socket closed
          if !socket.is_open() && !socket.is_active() {
            completed.push(idx);
          }
        }
      }

      // Remove completed connections (in reverse order)
      if !completed.is_empty() {
        active = true;
      }
      completed.sort_unstable();
      completed.dedup();
      for idx in completed.into_iter().rev() {
        let conn = connections.remove(idx);
        let resolving = conn
          .udp
          .into_iter()
          .flat_map(|udp| udp.names)
          .filter_map(|name| match name.state {
            UdpNameState::Resolving { lookup, .. } => Some(lookup),
            UdpNameState::Resolved(_) => None,
          })
          .chain(conn.pending_dns.map(|pending| pending.lookup));
        for lookup in resolving {
          sockets
            .get_mut::<dns::Socket>(dns_handle)
            .cancel_query(lookup.query);
        }
        sockets.remove(conn.smol_handle);
      }

      // Timer ticks for WireGuard keepalives
      if last_timer_tick.elapsed() >= WG_TIMER_INTERVAL {
        device.tick_timers();
        last_timer_tick = std::time::Instant::now();
      }

      // Wait for the next pass: briefly while traffic flows, longer while the
      // tunnel is idle, never past a smoltcp or WireGuard timer, and no
      // longer than it takes a new SOCKS5 connection to arrive.
      let smoltcp_due = iface
        .poll_delay(SmolInstant::now(), &sockets)
        .map(|due| std::time::Duration::from_millis(due.total_millis()));
      let timer_due = WG_TIMER_INTERVAL.saturating_sub(last_timer_tick.elapsed());
      let due = Some(smoltcp_due.map_or(timer_due, |due| due.min(timer_due)));
      let wait = idle.next_wait(active, due);
      accepted = next_pass(&device, &listener, wait).await;
    }
  }
}

/// Waits for a datagram from the peer, a new SOCKS5 connection or `wait`,
/// whichever comes first, and returns the connection if one came. A datagram
/// must end the wait: the UDP socket holds about a millisecond of a fast
/// download (Linux gives it 208 KiB, and an unprivileged process cannot raise
/// that), and each datagram it drops makes the server's TCP slow down for
/// many round trips.
async fn next_pass(device: &WgDevice, listener: &TcpListener, wait: Duration) -> Option<TcpStream> {
  tokio::select! {
    _ = device.readable.readable() => None,
    result = listener.accept() => match result {
      Ok((stream, _addr)) => Some(stream),
      Err(e) => {
        crate::proxy_server::warn_throttled(&format!("SOCKS5 accept failed err=\"{e}\""));
        tokio::time::sleep(wait).await;
        None
      }
    },
    _ = tokio::time::sleep(wait) => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_parse_cidr_ipv4() {
    let (cidr, ip) = parse_one_cidr("10.0.0.2/24").unwrap();
    assert_eq!(cidr.prefix_len(), 24);
    assert_eq!(ip, IpAddress::Ipv4(Ipv4Address::new(10, 0, 0, 2)));
  }

  #[test]
  fn a_datagram_names_an_address_or_a_host() {
    let v4 = [0, 0, 0, 1, 192, 0, 2, 1, 1, 187, b'x'];
    assert_eq!(
      parse_udp_datagram(&v4),
      Some((
        UdpTarget::Address(IpEndpoint::new(
          IpAddress::Ipv4(Ipv4Address::new(192, 0, 2, 1)),
          443
        )),
        10
      ))
    );
    let named = [0, 0, 0, 3, 3, b'a', b'.', b'b', 1, 187, b'x'];
    assert_eq!(
      parse_udp_datagram(&named),
      Some((UdpTarget::Name("a.b".to_string(), 443), 10))
    );
    for cut in 0..10 {
      assert_eq!(parse_udp_datagram(&named[..cut]), None, "{cut}");
    }
    let fragment = [0, 0, 1, 3, 3, b'a', b'.', b'b', 1, 187];
    assert_eq!(parse_udp_datagram(&fragment), None);
  }

  #[test]
  fn test_parse_cidr_no_prefix() {
    let (cidr, _) = parse_one_cidr("10.0.0.2").unwrap();
    assert_eq!(cidr.prefix_len(), 32);
  }

  #[test]
  fn test_parse_cidr_ipv6_default_prefix() {
    let (cidr, ip) = parse_one_cidr("fd00::2").unwrap();
    assert_eq!(cidr.prefix_len(), 128);
    assert!(matches!(ip, IpAddress::Ipv6(_)));
  }

  #[test]
  fn test_parse_cidr_addresses_dual_stack() {
    let addrs = parse_cidr_addresses("10.0.0.2/24, fd00::2/128").unwrap();
    assert_eq!(addrs.len(), 2);
    assert_eq!(addrs[0].1, IpAddress::Ipv4(Ipv4Address::new(10, 0, 0, 2)));
    assert!(matches!(addrs[1].1, IpAddress::Ipv6(_)));
    assert!(addrs.iter().any(|(_, ip)| matches!(ip, IpAddress::Ipv4(_))));
    assert!(addrs.iter().any(|(_, ip)| matches!(ip, IpAddress::Ipv6(_))));
  }

  #[tokio::test]
  async fn a_datagram_from_the_peer_ends_the_wait() {
    use base64::Engine as _;
    use boringtun::x25519::{PublicKey, StaticSecret};
    let b64 = base64::engine::general_purpose::STANDARD;
    let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
    let config = WireGuardConfig {
      private_key: b64.encode([1u8; 32]),
      address: "10.0.0.2/24".to_string(),
      dns: None,
      mtu: None,
      peer_public_key: b64.encode(PublicKey::from(&StaticSecret::from([2u8; 32])).as_bytes()),
      peer_endpoint: peer.local_addr().unwrap().to_string(),
      allowed_ips: vec!["0.0.0.0/0".to_string()],
      persistent_keepalive: None,
      preshared_key: None,
      amnezia: None,
    };
    let link = PeerLink::connect(&config).unwrap();
    let mut device = WgDevice::new(link, Box::new(new_tunnel(&config).unwrap())).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = device.link.socket().local_addr().unwrap().port();

    peer.send_to(b"datagram", ("127.0.0.1", port)).unwrap();
    let waited = std::time::Instant::now();
    next_pass(&device, &listener, Duration::from_secs(5)).await;
    assert!(
      waited.elapsed() < Duration::from_secs(1),
      "a datagram ends the wait, it does not sit in the socket until a timer"
    );

    assert_eq!(device.pump_wg_to_rx(), 1);
    let waited = std::time::Instant::now();
    next_pass(&device, &listener, Duration::from_millis(50)).await;
    assert!(
      waited.elapsed() >= Duration::from_millis(40),
      "a drained socket lets the loop sleep"
    );
  }

  #[test]
  fn an_idle_loop_backs_off_and_activity_resets_it() {
    use std::time::Duration;
    let ms = Duration::from_millis;
    let mut idle = IdleBackoff::new();
    assert_eq!(idle.next_wait(true, None), ms(1), "traffic keeps 1 ms");
    let waits: Vec<_> = (0..5).map(|_| idle.next_wait(false, None)).collect();
    assert_eq!(
      waits,
      vec![ms(2), ms(4), ms(8), ms(8), ms(8)],
      "an idle tunnel doubles up to 8 ms"
    );
    assert_eq!(idle.next_wait(true, None), ms(1), "activity drops it back");
    assert_eq!(idle.next_wait(false, None), ms(2));
  }

  #[test]
  fn the_backoff_never_sleeps_past_a_timer_or_spins() {
    use std::time::Duration;
    let ms = Duration::from_millis;
    let mut idle = IdleBackoff::new();
    for _ in 0..10 {
      idle.next_wait(false, None);
    }
    assert_eq!(idle.next_wait(false, Some(ms(5))), ms(5), "a due timer");
    assert_eq!(
      idle.next_wait(false, Some(Duration::ZERO)),
      ms(1),
      "a timer due now still waits 1 ms, so the loop never spins"
    );
    assert_eq!(idle.next_wait(false, Some(ms(500))), ms(8));
  }
}
