//! A SOCKS5 proxy on loopback that relays UDP, for tests. It stands in for the
//! internet behind a real proxy, so no datagram leaves the machine: STUN is
//! answered, every other datagram comes back as an echo. It serves only
//! `UDP ASSOCIATE`.

#![allow(dead_code)]

use super::connect_udp_proxy::answer_to;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::{AbortHandle, JoinHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
  Carries,
  /// Grants the association and drops every datagram.
  Silent,
  Refuses,
}

struct State {
  mode: Mode,
  /// The name or address of each datagram's destination, once each.
  targets: Vec<String>,
  relay_ports: Vec<u16>,
  associations: Vec<AbortHandle>,
}

pub struct Socks5UdpProxy {
  pub port: u16,
  state: Arc<Mutex<State>>,
  acceptor: JoinHandle<()>,
}

impl Socks5UdpProxy {
  pub async fn start(mode: Mode) -> Self {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(Mutex::new(State {
      mode,
      targets: Vec::new(),
      relay_ports: Vec::new(),
      associations: Vec::new(),
    }));
    let shared = state.clone();
    let acceptor = tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        let task = tokio::spawn(associate(stream, shared.clone()));
        shared
          .lock()
          .unwrap()
          .associations
          .push(task.abort_handle());
      }
    });
    Self {
      port,
      state,
      acceptor,
    }
  }

  pub fn set_mode(&self, mode: Mode) {
    self.state.lock().unwrap().mode = mode;
  }

  pub fn targets(&self) -> Vec<String> {
    self.state.lock().unwrap().targets.clone()
  }

  pub fn relay_ports(&self) -> Vec<u16> {
    self.state.lock().unwrap().relay_ports.clone()
  }

  /// Ends every association, as a proxy that restarts does.
  pub fn cut(&self) {
    for association in self.state.lock().unwrap().associations.drain(..) {
      association.abort();
    }
  }
}

impl Drop for Socks5UdpProxy {
  fn drop(&mut self) {
    self.acceptor.abort();
    self.cut();
  }
}

async fn associate(mut stream: TcpStream, state: Arc<Mutex<State>>) {
  let mut greeting = [0u8; 3];
  if stream.read_exact(&mut greeting).await.is_err() {
    return;
  }
  let _ = stream.write_all(&[5, 0]).await;
  let mut request = [0u8; 10];
  if stream.read_exact(&mut request).await.is_err() {
    return;
  }
  if request[1] != 3 || state.lock().unwrap().mode == Mode::Refuses {
    let _ = stream.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await;
    return;
  }
  let relay = UdpSocket::bind("127.0.0.1:0").await.unwrap();
  let port = relay.local_addr().unwrap().port();
  state.lock().unwrap().relay_ports.push(port);
  let [high, low] = port.to_be_bytes();
  let _ = stream
    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, high, low])
    .await;
  let (mut control, mut datagram) = ([0u8; 16], vec![0u8; 65_536]);
  loop {
    tokio::select! {
      read = stream.read(&mut control) => {
        if matches!(read, Ok(0) | Err(_)) {
          return;
        }
      }
      got = relay.recv_from(&mut datagram) => {
        let Ok((len, from)) = got else { continue };
        let (target, header) = match datagram[3] {
          1 => (format!("{}.{}.{}.{}", datagram[4], datagram[5], datagram[6], datagram[7]), 10),
          3 => {
            let end = 5 + datagram[4] as usize;
            (String::from_utf8_lossy(&datagram[5..end]).to_string(), end + 2)
          }
          _ => ("ipv6".to_string(), 22),
        };
        let mode = {
          let mut state = state.lock().unwrap();
          if !state.targets.contains(&target) {
            state.targets.push(target);
          }
          state.mode
        };
        if mode != Mode::Carries {
          continue;
        }
        // The answer names an address as its source, as a real relay's does.
        let mut answer = vec![0, 0, 0, 1, 203, 0, 113, 9, 1, 187];
        answer.extend(answer_to(&datagram[header..len], "203.0.113.7:41000".parse().unwrap()));
        let _ = relay.send_to(&answer, from).await;
      }
    }
  }
}
