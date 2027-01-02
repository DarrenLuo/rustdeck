use crate::error::{AppError, AppResult};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use tokio::net::UdpSocket;

/// Parses a MAC address in any of the following case-insensitive formats:
/// - `AA:BB:CC:DD:EE:FF`
/// - `AA-BB-CC-DD-EE-FF`
/// - `AABBCCDDEEFF`
/// - `AABB.CCDD.EEFF`
pub fn parse_mac_address(input: &str) -> Result<[u8; 6], String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("MAC address is empty".to_string());
    }

    let hex_str: String = if trimmed.len() == 12 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        trimmed.to_string()
    } else if trimmed.contains(':') && !trimmed.contains('-') && !trimmed.contains('.') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() != 6
            || !parts
                .iter()
                .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(format!("Invalid MAC address format: '{trimmed}'"));
        }
        parts.concat()
    } else if trimmed.contains('-') && !trimmed.contains(':') && !trimmed.contains('.') {
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() != 6
            || !parts
                .iter()
                .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(format!("Invalid MAC address format: '{trimmed}'"));
        }
        parts.concat()
    } else if trimmed.contains('.') && !trimmed.contains(':') && !trimmed.contains('-') {
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() != 3
            || !parts
                .iter()
                .all(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(format!("Invalid MAC address format: '{trimmed}'"));
        }
        parts.concat()
    } else {
        return Err(format!("Invalid MAC address format: '{trimmed}'"));
    };

    let mut bytes = [0u8; 6];
    for (i, slot) in bytes.iter_mut().enumerate() {
        let pair = &hex_str[i * 2..i * 2 + 2];
        *slot = u8::from_str_radix(pair, 16)
            .map_err(|_| format!("Invalid hex byte '{pair}' in MAC address"))?;
    }
    Ok(bytes)
}

/// Formats a 6-byte MAC address as canonical uppercase `AA:BB:CC:DD:EE:FF`.
pub fn format_mac_address(mac: [u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// Constructs a standard 102-byte Wake-on-LAN Magic Packet:
/// 6 bytes of `0xFF` followed by the 6-byte MAC address repeated 16 times.
pub fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0u8; 102];
    packet[0..6].fill(0xFF);
    for i in 0..16 {
        let start = 6 + i * 6;
        packet[start..start + 6].copy_from_slice(&mac);
    }
    packet
}

pub(crate) fn resolve_broadcast_target(broadcast_addr: &str) -> AppResult<SocketAddr> {
    let trimmed = broadcast_addr.trim();
    if trimmed.is_empty() {
        return Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), 9));
    }
    let addr = trimmed
        .parse::<SocketAddr>()
        .or_else(|_| trimmed.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 9)))
        .map_err(|_| AppError::bad_request("WOL broadcast must be an IP address or IP:port"))?;
    let ip = addr.ip().to_canonical();
    let link_local = match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    };
    if ip.is_loopback() || ip.is_unspecified() || link_local {
        return Err(AppError::bad_request("Invalid WOL broadcast destination"));
    }
    Ok(addr)
}

/// Sends a Wake-on-LAN Magic Packet via async UDP broadcast and returns `(canonical_mac, target)`.
pub async fn send_wol(mac_str: &str, broadcast_addr: &str) -> AppResult<(String, String)> {
    let mac = parse_mac_address(mac_str).map_err(AppError::bad_request)?;
    let canonical_mac = format_mac_address(mac);
    let target_addr = resolve_broadcast_target(broadcast_addr)?;
    let target = target_addr.to_string();
    let packet = build_magic_packet(mac);

    let bind_addr = if target_addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };

    let socket = UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| AppError::internal(format!("Failed to bind UDP socket for WOL: {e}")))?;
    socket
        .set_broadcast(true)
        .map_err(|e| AppError::internal(format!("Failed to enable UDP broadcast for WOL: {e}")))?;
    socket
        .send_to(&packet, target_addr)
        .await
        .map_err(|e| AppError::internal(format!("Failed to send WOL packet to {target}: {e}")))?;

    Ok((canonical_mac, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_supported_mac_variants() {
        let expected = [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF];
        assert_eq!(parse_mac_address("AA:BB:CC:DD:EE:FF").unwrap(), expected);
        assert_eq!(parse_mac_address("aa-bb-cc-dd-ee-ff").unwrap(), expected);
        assert_eq!(parse_mac_address("aAbBcCdDeEfF").unwrap(), expected);
        assert_eq!(parse_mac_address("  aabb.ccdd.eeff  ").unwrap(), expected);
        assert_eq!(format_mac_address(expected), "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn reject_invalid_mac_addresses() {
        for bad in [
            "",
            "   ",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:FF:00",
            "AA:BB:CC:DD:EE:GG",
            "AA:BB-CC:DD:EE:FF",
            "AA:B:CC:DD:EE:FF",
            "AABB.CCDD.EEF",
            "not-a-mac",
        ] {
            assert!(
                parse_mac_address(bad).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn magic_packet_has_standard_102_byte_layout() {
        let mac = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB];
        let pkt = build_magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[0..6], &[0xFF; 6]);
        for i in 0..16 {
            let start = 6 + i * 6;
            assert_eq!(&pkt[start..start + 6], &mac, "mismatch at repetition {i}");
        }
    }

    #[test]
    fn resolve_broadcast_target_defaults_ports_and_rejects_hostnames() {
        assert_eq!(
            resolve_broadcast_target("").unwrap().to_string(),
            "255.255.255.255:9"
        );
        assert_eq!(
            resolve_broadcast_target("  ").unwrap().to_string(),
            "255.255.255.255:9"
        );
        assert_eq!(
            resolve_broadcast_target("192.168.1.255")
                .unwrap()
                .to_string(),
            "192.168.1.255:9"
        );
        assert_eq!(
            resolve_broadcast_target("192.168.1.255:7")
                .unwrap()
                .to_string(),
            "192.168.1.255:7"
        );
        for addr in [
            "127.0.0.1:9",
            "0.0.0.0",
            "169.254.1.2",
            "[::1]:7",
            "::",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(resolve_broadcast_target(addr).is_err(), "{addr}");
        }
        assert!(resolve_broadcast_target("example.com:9").is_err());
        assert!(resolve_broadcast_target("evil.internal").is_err());
    }
}
