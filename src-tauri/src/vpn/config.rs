//! VPN configuration types and parsing.

use super::amnezia::AmneziaParams;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

/// VPN-related errors
#[derive(Error, Debug)]
pub enum VpnError {
  #[error("Unknown VPN config format")]
  UnknownFormat,
  #[error("Invalid WireGuard config: {0}")]
  InvalidWireGuard(String),
  #[error("Storage error: {0}")]
  Storage(String),
  #[error("Connection error: {0}")]
  Connection(String),
  #[error("Encryption error: {0}")]
  Encryption(String),
  #[error("IO error: {0}")]
  Io(#[from] std::io::Error),
  #[error("VPN not found: {0}")]
  NotFound(String),
  #[error("Tunnel error: {0}")]
  Tunnel(String),
  /// The key that seals stored configs exists but cannot be read. Shown as
  /// the error code itself, so a command that passes the text on is
  /// translated by the frontend.
  #[error("{{\"code\":\"VPN_KEY_UNREADABLE\"}}")]
  KeyUnreadable,
}

/// The type of VPN configuration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VpnType {
  WireGuard,
}

impl std::fmt::Display for VpnType {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      VpnType::WireGuard => write!(f, "WireGuard"),
    }
  }
}

/// A stored VPN configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnConfig {
  pub id: String,
  pub name: String,
  pub vpn_type: VpnType,
  pub config_data: String, // Raw config content (encrypted at rest)
  pub created_at: i64,
  pub last_used: Option<i64>,
  #[serde(default)]
  pub sync_enabled: bool,
  #[serde(default)]
  pub last_sync: Option<u64>,
  /// Unix seconds of the last meaningful user edit. Source of truth for sync
  /// conflict resolution (last-write-wins); bumped on config edits only.
  #[serde(default)]
  pub updated_at: Option<u64>,
}

/// Parsed WireGuard configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireGuardConfig {
  pub private_key: String,
  pub address: String,
  pub dns: Option<String>,
  pub mtu: Option<u16>,
  pub peer_public_key: String,
  pub peer_endpoint: String,
  pub allowed_ips: Vec<String>,
  pub persistent_keepalive: Option<u16>,
  pub preshared_key: Option<String>,
  /// AmneziaWG settings; `None` for plain WireGuard.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub amnezia: Option<AmneziaParams>,
}

/// The values the VPN form edits, as the config file writes them. Saving them
/// keeps every other line of a stored config: AmneziaWG settings, comments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireGuardFields {
  pub private_key: String,
  pub address: String,
  pub dns: String,
  pub mtu: String,
  pub peer_public_key: String,
  pub peer_endpoint: String,
  pub allowed_ips: String,
  pub persistent_keepalive: String,
  pub preshared_key: String,
}

/// The section a config line starts, if it is a section header.
fn section_header(line: &str) -> Option<&'static str> {
  match line.trim() {
    "[Interface]" => Some("Interface"),
    "[Peer]" => Some("Peer"),
    _ => None,
  }
}

impl WireGuardFields {
  fn slot(&mut self, section: &str, key: &str) -> Option<&mut String> {
    Some(match (section, key) {
      ("Interface", "PrivateKey") => &mut self.private_key,
      ("Interface", "Address") => &mut self.address,
      ("Interface", "DNS") => &mut self.dns,
      ("Interface", "MTU") => &mut self.mtu,
      ("Peer", "PublicKey") => &mut self.peer_public_key,
      ("Peer", "Endpoint") => &mut self.peer_endpoint,
      ("Peer", "AllowedIPs") => &mut self.allowed_ips,
      ("Peer", "PersistentKeepalive") => &mut self.persistent_keepalive,
      ("Peer", "PresharedKey") => &mut self.preshared_key,
      _ => return None,
    })
  }

  /// In file order: section, key, value.
  fn entries(&self) -> [(&'static str, &'static str, &str); 9] {
    [
      ("Interface", "PrivateKey", &self.private_key),
      ("Interface", "Address", &self.address),
      ("Interface", "DNS", &self.dns),
      ("Interface", "MTU", &self.mtu),
      ("Peer", "PublicKey", &self.peer_public_key),
      ("Peer", "Endpoint", &self.peer_endpoint),
      ("Peer", "AllowedIPs", &self.allowed_ips),
      ("Peer", "PersistentKeepalive", &self.persistent_keepalive),
      ("Peer", "PresharedKey", &self.preshared_key),
    ]
  }

  /// The form's values in `content`. A key set twice reads as its last value,
  /// as `parse_wireguard_config` reads it.
  pub fn read(content: &str) -> Self {
    let mut fields = Self::default();
    let mut section = None;
    for line in content.strip_prefix('\u{feff}').unwrap_or(content).lines() {
      if let Some(header) = section_header(line) {
        section = Some(header);
      } else if let (Some(section), Some((key, value))) = (section, line.split_once('=')) {
        if let Some(slot) = fields.slot(section, key.trim()) {
          *slot = value.trim().to_string();
        }
      }
    }
    fields
  }

  /// `content` with these values: each key's first line takes the new value,
  /// a key with no line yet goes at the end of its section, and an empty
  /// value removes the key. Other lines stay as they are.
  pub fn write_into(&self, content: &str) -> String {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let entries = self.entries();
    let mut written = [false; 9];
    let mut lines: Vec<(Option<&str>, String)> = Vec::new();
    let mut section = None;
    for line in content.lines() {
      if let Some(header) = section_header(line) {
        section = Some(header);
      } else if let (Some(current), Some((key, _))) = (section, line.split_once('=')) {
        let key = key.trim();
        if let Some(i) = entries
          .iter()
          .position(|(s, k, _)| *s == current && *k == key)
        {
          let value = entries[i].2.trim();
          if !written[i] && !value.is_empty() {
            lines.push((section, format!("{key} = {value}")));
          }
          written[i] = true;
          continue;
        }
      }
      lines.push((section, line.to_string()));
    }
    for (i, (entry_section, key, value)) in entries.iter().enumerate() {
      let value = value.trim();
      if written[i] || value.is_empty() {
        continue;
      }
      let line = (Some(*entry_section), format!("{key} = {value}"));
      match lines
        .iter()
        .rposition(|(s, text)| *s == Some(*entry_section) && !text.trim().is_empty())
      {
        Some(last) => lines.insert(last + 1, line),
        None => {
          if lines
            .last()
            .is_some_and(|(_, text)| !text.trim().is_empty())
          {
            lines.push((None, String::new()));
          }
          lines.push((Some(*entry_section), format!("[{entry_section}]")));
          lines.push(line);
        }
      }
    }
    let mut text = lines
      .into_iter()
      .map(|(_, text)| text)
      .collect::<Vec<_>>()
      .join("\n");
    text.push('\n');
    text
  }
}

/// Result of importing a VPN configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnImportResult {
  pub success: bool,
  pub vpn_id: Option<String>,
  pub vpn_type: Option<VpnType>,
  pub name: String,
  pub error: Option<String>,
}

/// VPN connection status
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnStatus {
  pub connected: bool,
  pub vpn_id: String,
  pub connected_at: Option<i64>,
  pub bytes_sent: Option<u64>,
  pub bytes_received: Option<u64>,
  pub last_handshake: Option<i64>,
}

/// Detect the VPN type from file content and filename
pub fn detect_vpn_type(content: &str, filename: &str) -> Result<VpnType, VpnError> {
  let filename_lower = filename.to_lowercase();

  if filename_lower.ends_with(".conf")
    && content.contains("[Interface]")
    && content.contains("[Peer]")
  {
    return Ok(VpnType::WireGuard);
  }

  if content.contains("[Interface]") && content.contains("PrivateKey") && content.contains("[Peer]")
  {
    return Ok(VpnType::WireGuard);
  }

  Err(VpnError::UnknownFormat)
}

/// Parse a WireGuard configuration file
pub fn parse_wireguard_config(content: &str) -> Result<WireGuardConfig, VpnError> {
  let mut interface: HashMap<String, String> = HashMap::new();
  let mut peer: HashMap<String, String> = HashMap::new();
  let mut current_section: Option<&str> = None;

  // Strip a UTF-8 BOM if present — some editors/tools emit one and it would
  // otherwise prepend invisible bytes to the first section header
  let content = content.strip_prefix('\u{feff}').unwrap_or(content);

  for line in content.lines() {
    let line = line.trim();

    // Skip empty lines and comments
    if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
      continue;
    }

    // Check for section headers
    if line == "[Interface]" {
      current_section = Some("interface");
      continue;
    }
    // Start a fresh map on every [Peer]. This config models exactly one peer,
    // so without the reset a second block overwrites only the keys it declares
    // and leaves the first peer's remaining values in place, yielding a peer
    // (one endpoint, another peer's preshared key) that appears nowhere in the
    // file. The last block listed wins, as it did before for the keys it sets.
    if line == "[Peer]" {
      peer.clear();
      current_section = Some("peer");
      continue;
    }

    // Parse key-value pairs (split on the first `=` so base64 padding is preserved)
    if let Some((key, value)) = line.split_once('=') {
      let key = key.trim().to_string();
      let value = value.trim().to_string();

      match current_section {
        Some("interface") => {
          interface.insert(key, value);
        }
        Some("peer") => {
          peer.insert(key, value);
        }
        _ => {}
      }
    }
  }

  // Validate required fields
  let private_key = interface
    .get("PrivateKey")
    .ok_or_else(|| VpnError::InvalidWireGuard("Missing PrivateKey in [Interface]".to_string()))?
    .clone();
  validate_wireguard_key(&private_key, "PrivateKey")?;

  let address = interface
    .get("Address")
    .ok_or_else(|| VpnError::InvalidWireGuard("Missing Address in [Interface]".to_string()))?
    .clone();

  let peer_public_key = peer
    .get("PublicKey")
    .ok_or_else(|| VpnError::InvalidWireGuard("Missing PublicKey in [Peer]".to_string()))?
    .clone();
  validate_wireguard_key(&peer_public_key, "PublicKey")?;

  let peer_endpoint = peer
    .get("Endpoint")
    .ok_or_else(|| VpnError::InvalidWireGuard("Missing Endpoint in [Peer]".to_string()))?
    .clone();

  let allowed_ips = peer
    .get("AllowedIPs")
    .map(|s| s.split(',').map(|ip| ip.trim().to_string()).collect())
    .unwrap_or_else(|| vec!["0.0.0.0/0".to_string()]);

  let persistent_keepalive = peer.get("PersistentKeepalive").and_then(|s| s.parse().ok());

  let dns = interface.get("DNS").cloned();
  let mtu = interface.get("MTU").and_then(|s| s.parse().ok());
  let preshared_key = peer.get("PresharedKey").cloned();
  if let Some(ref psk) = preshared_key {
    validate_wireguard_key(psk, "PresharedKey")?;
  }

  Ok(WireGuardConfig {
    private_key,
    address,
    dns,
    mtu,
    peer_public_key,
    peer_endpoint,
    allowed_ips,
    persistent_keepalive,
    preshared_key,
    amnezia: AmneziaParams::from_interface(&interface)?,
  })
}

/// Count the `[Peer]` sections in a WireGuard config.
///
/// `parse_wireguard_config` resolves a multi-peer file to its last peer, which
/// is not the tunnel the user described. Paths that take a config in use this
/// to refuse one; paths that read an already-stored config keep parsing it.
pub fn wireguard_peer_count(content: &str) -> usize {
  let content = content.strip_prefix('\u{feff}').unwrap_or(content);
  content
    .lines()
    .filter(|line| line.trim() == "[Peer]")
    .count()
}

/// Validate that a WireGuard key is a base64-encoded 32-byte value.
fn validate_wireguard_key(key: &str, field: &str) -> Result<(), VpnError> {
  decode_key(key, field).map(|_| ())
}

/// Characters a copied key can carry that no one sees: zero-width spaces and
/// joiners, a byte order mark, a soft hyphen.
fn is_invisible(c: char) -> bool {
  matches!(
    c,
    '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
  )
}

/// A base64-encoded 32-byte key, as `wg genkey` writes it or as a copy leaves
/// it: with or without its closing `=`, broken over lines, with spaces or
/// invisible characters, or in the URL-safe alphabet some tools write. The
/// error names the field and shows the start of the bad value, so a redacted
/// or masked key is easy to spot.
pub(super) fn decode_key(key: &str, field: &str) -> Result<[u8; 32], VpnError> {
  use base64::Engine;

  let cleaned: String = key
    .chars()
    .filter(|c| !c.is_whitespace() && !is_invisible(*c))
    .map(|c| match c {
      '-' => '+',
      '_' => '/',
      c => c,
    })
    .collect();
  let decoded = base64::engine::general_purpose::STANDARD_PAD_INDIFFERENT
    .decode(&cleaned)
    .map_err(|e| {
      let preview: String = key.chars().take(8).collect();
      VpnError::InvalidWireGuard(format!(
        "{field} is not valid base64 (starts with {preview:?}): {e}. \
         Expected a 32-byte base64-encoded key (44 chars ending with '=')."
      ))
    })?;
  if decoded.len() != 32 {
    return Err(VpnError::InvalidWireGuard(format!(
      "{field} decoded to {} bytes (expected 32). The config may be truncated or malformed.",
      decoded.len()
    )));
  }
  let mut bytes = [0u8; 32];
  bytes.copy_from_slice(&decoded);
  Ok(bytes)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_detect_wireguard_by_extension() {
    let content = "[Interface]\nPrivateKey = test\n[Peer]\nPublicKey = test";
    assert_eq!(
      detect_vpn_type(content, "test.conf").unwrap(),
      VpnType::WireGuard
    );
  }

  #[test]
  fn test_detect_wireguard_by_content() {
    let content = "[Interface]\nPrivateKey = testkey123\nAddress = 10.0.0.2/24\n\n[Peer]\nPublicKey = peerkey456\nEndpoint = vpn.example.com:51820";
    assert_eq!(
      detect_vpn_type(content, "config").unwrap(),
      VpnType::WireGuard
    );
  }

  #[test]
  fn test_detect_unknown_format() {
    let content = "random text that is not a vpn config";
    assert!(detect_vpn_type(content, "random.txt").is_err());
  }

  #[test]
  fn test_reject_openvpn_content() {
    let content = "client\ndev tun\nproto udp\nremote vpn.example.com 1194";
    assert!(detect_vpn_type(content, "test.ovpn").is_err());
    assert!(detect_vpn_type(content, "config").is_err());
  }

  #[test]
  fn test_parse_wireguard_config() {
    let content = r#"
[Interface]
PrivateKey = YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=
Address = 10.0.0.2/24
DNS = 1.1.1.1
MTU = 1420

[Peer]
PublicKey = YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI=
Endpoint = vpn.example.com:51820
AllowedIPs = 0.0.0.0/0, ::/0
PersistentKeepalive = 25
"#;

    let config = parse_wireguard_config(content).unwrap();
    assert_eq!(
      config.private_key,
      "YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE="
    );
    assert_eq!(config.address, "10.0.0.2/24");
    assert_eq!(config.dns, Some("1.1.1.1".to_string()));
    assert_eq!(config.mtu, Some(1420));
    assert_eq!(
      config.peer_public_key,
      "YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI="
    );
    assert_eq!(config.peer_endpoint, "vpn.example.com:51820");
    assert_eq!(config.allowed_ips, vec!["0.0.0.0/0", "::/0"]);
    assert_eq!(config.persistent_keepalive, Some(25));
  }

  #[test]
  fn test_parse_wireguard_config_minimal() {
    let content = r#"
[Interface]
PrivateKey = YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=
Address = 10.0.0.2/32

[Peer]
PublicKey = YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI=
Endpoint = 1.2.3.4:51820
"#;

    let config = parse_wireguard_config(content).unwrap();
    assert_eq!(
      config.private_key,
      "YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE="
    );
    assert_eq!(config.address, "10.0.0.2/32");
    assert!(config.dns.is_none());
    assert!(config.mtu.is_none());
    assert_eq!(
      config.peer_public_key,
      "YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI="
    );
    assert_eq!(config.peer_endpoint, "1.2.3.4:51820");
  }

  #[test]
  fn test_parse_wireguard_config_takes_the_last_peer_whole() {
    // Peer A carries a preshared key and a split-tunnel AllowedIPs, peer B
    // carries neither. The parsed peer must be B alone: before the per-section
    // reset, B's identity inherited A's preshared key and the tunnel handshook
    // against a peer that existed in no input block.
    let content = r#"
[Interface]
PrivateKey = YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=
Address = 10.0.0.2/24

[Peer]
PublicKey = YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI=
Endpoint = a.example.com:51820
AllowedIPs = 10.0.0.0/24
PresharedKey = ZGRkZGRkZGRkZGRkZGRkZGRkZGRkZGRkZGRkZGRkZGQ=

[Peer]
PublicKey = Y2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2M=
Endpoint = b.example.com:51820
"#;

    let config = parse_wireguard_config(content).unwrap();
    assert_eq!(
      config.peer_public_key,
      "Y2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2M="
    );
    assert_eq!(config.peer_endpoint, "b.example.com:51820");
    assert!(config.preshared_key.is_none());
    assert_eq!(config.allowed_ips, vec!["0.0.0.0/0"]);
  }

  #[test]
  fn test_wireguard_peer_count() {
    let single = "[Interface]\nPrivateKey = k\n\n[Peer]\nPublicKey = p\n";
    let multi = "[Interface]\nPrivateKey = k\n\n[Peer]\nPublicKey = p\n\n[Peer]\nPublicKey = q\n";

    assert_eq!(wireguard_peer_count(single), 1);
    assert_eq!(wireguard_peer_count(multi), 2);
    assert_eq!(wireguard_peer_count("[Interface]\nPrivateKey = k\n"), 0);
    // A commented-out header is not a section.
    assert_eq!(wireguard_peer_count("# [Peer]\n"), 0);
  }

  const AMNEZIA_CONF: &str = "[Interface]\n\
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n\
Address = 10.0.0.2/32\n\
Jc = 4\n\
# kept comment\n\
\n\
[Peer]\n\
PublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\n\
Endpoint = 203.0.113.1:51820\n\
AllowedIPs = 0.0.0.0/0\n\
PersistentKeepalive = 25\n";

  #[test]
  fn form_values_save_without_touching_other_lines() {
    let mut fields = WireGuardFields::read(AMNEZIA_CONF);
    assert_eq!(fields.address, "10.0.0.2/32");
    assert_eq!(fields.peer_endpoint, "203.0.113.1:51820");
    assert_eq!(fields.persistent_keepalive, "25");
    assert_eq!(fields.dns, "");

    fields.peer_endpoint = "198.51.100.7:443".into();
    fields.dns = "1.1.1.1".into();
    fields.persistent_keepalive = String::new();
    let saved = fields.write_into(AMNEZIA_CONF);

    assert_eq!(WireGuardFields::read(&saved), fields);
    assert!(saved.contains("Jc = 4\n"));
    assert!(saved.contains("# kept comment\n"));
    assert!(!saved.contains("PersistentKeepalive"));
    let parsed = parse_wireguard_config(&saved).unwrap();
    assert_eq!(parsed.peer_endpoint, "198.51.100.7:443");
    assert_eq!(parsed.dns.as_deref(), Some("1.1.1.1"));
    assert!(parsed.amnezia.is_some());
    // DNS lands in [Interface], before the peer.
    assert!(saved.find("DNS").unwrap() < saved.find("[Peer]").unwrap());
  }

  #[test]
  fn form_values_make_a_whole_config_from_nothing() {
    let fields = WireGuardFields::read(AMNEZIA_CONF);
    let made = fields.write_into("");
    assert_eq!(WireGuardFields::read(&made), fields);
    assert!(parse_wireguard_config(&made).is_ok());
  }

  #[test]
  fn a_key_reads_with_or_without_its_padding() {
    let padded = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    assert_eq!(decode_key(padded, "PrivateKey").unwrap(), [0u8; 32]);
    assert_eq!(
      decode_key(padded.trim_end_matches('='), "PrivateKey").unwrap(),
      [0u8; 32]
    );
    assert!(decode_key("not-valid-base64!!!", "PrivateKey").is_err());
    // "abcd": valid base64, but not 32 bytes.
    assert!(decode_key("YWJjZA==", "PrivateKey").is_err());
  }

  /// What a key pasted into the form can look like after a copy from a web
  /// page, a chat or a PDF.
  #[test]
  fn a_real_key_reads_however_it_was_copied() {
    use base64::Engine;
    // Bytes whose base64 has a `+` and a `/`.
    let key = base64::engine::general_purpose::STANDARD.encode([0xfb; 32]);
    let bytes = decode_key(&key, "PrivateKey").unwrap();
    for copied in [
      format!(" {key}\n"),
      format!("{}\r\n{}", &key[..22], &key[22..]),
      format!("{}\u{200B}{}\u{FEFF}", &key[..10], &key[10..]),
      format!("{key}\u{00A0}"),
      key.replace('+', "-").replace('/', "_"),
      key.trim_end_matches('=').to_string(),
    ] {
      assert_eq!(
        decode_key(&copied, "PrivateKey").unwrap(),
        bytes,
        "{copied:?}"
      );
    }
    let config = format!(
      "[Interface]\nPrivateKey = {key}\u{200B}\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = {key}\nEndpoint = 203.0.113.1:51820\nAllowedIPs = 0.0.0.0/0\n"
    );
    assert!(parse_wireguard_config(&config).is_ok());
    // One character short is still a wrong key, not a padding question.
    assert!(decode_key(&key[1..], "PrivateKey").is_err());
  }

  #[test]
  fn test_parse_wireguard_missing_private_key() {
    let content = r#"
[Interface]
Address = 10.0.0.2/24

[Peer]
PublicKey = key
Endpoint = 1.2.3.4:51820
"#;

    let result = parse_wireguard_config(content);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("PrivateKey"));
  }
}
