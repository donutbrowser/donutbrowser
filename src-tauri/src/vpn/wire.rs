//! The UDP path to a WireGuard server, plain or AmneziaWG, and the handshake
//! that the tunnel worker and the launch's route check share.

use super::amnezia::Obfuscator;
use super::config::{decode_key, VpnError, WireGuardConfig};
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use std::borrow::Cow;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// A socket to one server. With AmneziaWG settings every datagram goes
/// through the obfuscator, so boringtun sees plain WireGuard either way.
pub struct PeerLink {
  socket: UdpSocket,
  peer: SocketAddr,
  obfuscator: Option<Obfuscator>,
}

impl PeerLink {
  /// Resolves the endpoint and binds a socket of its address family.
  pub fn connect(config: &WireGuardConfig) -> Result<Self, VpnError> {
    let peer = config
      .peer_endpoint
      .to_socket_addrs()
      .map_err(|e| {
        VpnError::Connection(format!(
          "Failed to resolve endpoint '{}': {e}",
          config.peer_endpoint
        ))
      })?
      .next()
      .ok_or_else(|| {
        VpnError::Connection(format!(
          "No addresses found for endpoint: {}",
          config.peer_endpoint
        ))
      })?;
    let bind = if peer.is_ipv6() {
      "[::]:0"
    } else {
      "0.0.0.0:0"
    };
    let socket = UdpSocket::bind(bind)
      .map_err(|e| VpnError::Connection(format!("Failed to create UDP socket: {e}")))?;
    let obfuscator = match &config.amnezia {
      Some(params) => {
        let private = StaticSecret::from(decode_key(&config.private_key, "PrivateKey")?);
        let peer_public = decode_key(&config.peer_public_key, "PublicKey")?;
        Some(Obfuscator::new(
          params.clone(),
          PublicKey::from(&private).as_bytes(),
          &peer_public,
        ))
      }
      None => None,
    };
    Ok(Self {
      socket,
      peer,
      obfuscator,
    })
  }

  pub fn peer(&self) -> SocketAddr {
    self.peer
  }

  pub fn socket(&self) -> &UdpSocket {
    &self.socket
  }

  pub fn is_amnezia(&self) -> bool {
    self.obfuscator.is_some()
  }

  /// Sends one message boringtun wrote.
  pub fn send(&mut self, packet: &[u8]) -> std::io::Result<()> {
    match &mut self.obfuscator {
      None => self.socket.send_to(packet, self.peer).map(drop),
      Some(obfuscator) => {
        for datagram in obfuscator.wrap(packet) {
          self.socket.send_to(&datagram, self.peer)?;
        }
        Ok(())
      }
    }
  }

  /// The next message for boringtun; `Ok(None)` when a datagram arrived
  /// that carries none, such as a cookie reply the obfuscator keeps.
  pub fn recv<'a>(&mut self, buf: &'a mut [u8]) -> std::io::Result<Option<Cow<'a, [u8]>>> {
    let (len, _) = self.socket.recv_from(buf)?;
    Ok(match &mut self.obfuscator {
      None => Some(Cow::Borrowed(&buf[..len])),
      Some(obfuscator) => obfuscator.unwrap(&buf[..len]).map(Cow::Owned),
    })
  }
}

/// boringtun's side of the tunnel.
pub fn new_tunnel(config: &WireGuardConfig) -> Result<Tunn, VpnError> {
  let private = decode_key(&config.private_key, "PrivateKey")?;
  let peer_public = decode_key(&config.peer_public_key, "PublicKey")?;
  let preshared = config
    .preshared_key
    .as_deref()
    .map(|key| decode_key(key, "PresharedKey"))
    .transpose()?;
  Ok(Tunn::new(
    StaticSecret::from(private),
    PublicKey::from(peer_public),
    preshared,
    config.persistent_keepalive,
    0,
    None,
  ))
}

/// Sends handshake initiations until the server answers one, waiting `wait`
/// for each. UDP loses packets, and peers take repeated initiations, so a
/// lost one costs only its wait. Returns how many it took.
pub fn handshake(
  tunn: &mut Tunn,
  link: &mut PeerLink,
  attempts: u32,
  wait: Duration,
) -> Result<u32, VpnError> {
  link
    .socket()
    .set_read_timeout(Some(wait))
    .map_err(|e| VpnError::Connection(format!("Failed to set timeout: {e}")))?;
  let mut last_error = String::from("no handshake attempt completed");
  let mut dst = vec![0u8; 2048];
  let mut recv_buf = vec![0u8; 2048];

  for attempt in 1..=attempts {
    match tunn.format_handshake_initiation(&mut dst, true) {
      TunnResult::WriteToNetwork(packet) => link
        .send(packet)
        .map_err(|e| VpnError::Connection(format!("Failed to send handshake: {e}")))?,
      TunnResult::Err(e) => {
        return Err(VpnError::Tunnel(format!(
          "Handshake initiation failed: {e:?}"
        )));
      }
      _ => {}
    }

    let reply = match link.recv(&mut recv_buf) {
      Ok(Some(reply)) => reply,
      // A cookie reply: the next initiation carries the cookie.
      Ok(None) => {
        last_error = "the server asked for a cookie".to_string();
        continue;
      }
      Err(e) => {
        log::debug!(
          "WireGuard handshake attempt timed out attempt={attempt}/{attempts} err=\"{e}\""
        );
        last_error = format!("timeout: {e}");
        continue;
      }
    };
    match tunn.decapsulate(None, &reply, &mut dst) {
      TunnResult::WriteToNetwork(response) => link
        .send(response)
        .map_err(|e| VpnError::Connection(format!("Failed to send response: {e}")))?,
      TunnResult::Err(e) => {
        last_error = format!("handshake response error: {e:?}");
        log::debug!(
          "WireGuard handshake attempt failed attempt={attempt}/{attempts} err=\"{last_error}\""
        );
        continue;
      }
      _ => {}
    }
    link
      .socket()
      .set_read_timeout(None)
      .map_err(|e| VpnError::Connection(format!("Failed to clear timeout: {e}")))?;
    return Ok(attempt);
  }

  Err(VpnError::Connection(format!(
    "Handshake failed after {attempts} attempts: {last_error}"
  )))
}
