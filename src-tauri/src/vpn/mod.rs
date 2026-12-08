//! VPN support module for WireGuard configurations.
//!
//! This module provides:
//! - WireGuard and AmneziaWG config parsing (`.conf` files)
//! - Encrypted storage for VPN configurations
//! - Tunnel management with userspace WireGuard (boringtun) routed through smoltcp

mod amnezia;
mod config;
pub mod socks5_server;
mod storage;
#[cfg(test)]
mod throughput_bench;
mod tunnel;
mod wire;
mod wireguard;

pub use amnezia::AmneziaParams;
pub use config::{
  detect_vpn_type, parse_wireguard_config, VpnConfig, VpnError, VpnImportResult, VpnStatus,
  VpnType, WireGuardConfig, WireGuardFields,
};
pub use storage::VpnStorage;
pub use tunnel::{TunnelManager, VpnTunnel};
pub use wire::{handshake, new_tunnel, PeerLink};
pub use wireguard::WireGuardTunnel;

use std::sync::LazyLock;
use std::sync::Mutex;

/// Global VPN storage instance
pub static VPN_STORAGE: LazyLock<Mutex<VpnStorage>> =
  LazyLock::new(|| Mutex::new(VpnStorage::new()));
