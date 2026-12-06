//! Target `WebSocket` URL validation and outbound LAN IPv4 discovery.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use url::Url;

use crate::error::ProtocolError;

/// Default `WebSocket` endpoint path exposed by Velocidrone (`ws://<lan-ip>:60003/velocidrone`).
pub const DEFAULT_WS_PATH: &str = "/velocidrone";

/// Resolves the target `WebSocket` URL from an explicit override or auto-detected LAN IPv4.
pub fn resolve_target_url(explicit_url: Option<&str>, port: u16) -> Result<Url, ProtocolError> {
    resolve_target_url_with(explicit_url, port, detect_outbound_lan_ipv4)
}

/// Resolves the target `WebSocket` URL using a caller-supplied LAN IPv4 detector.
pub fn resolve_target_url_with<F>(
    explicit_url: Option<&str>,
    port: u16,
    detect_lan_ip: F,
) -> Result<Url, ProtocolError>
where
    F: FnOnce() -> Result<Ipv4Addr, ProtocolError>,
{
    match explicit_url {
        Some(raw) => parse_explicit_ws_url(raw),
        None => build_lan_ws_url(detect_lan_ip()?, port),
    }
}

/// Detects the machine's primary outbound LAN IPv4 address via a zero-packet UDP route lookup.
pub fn detect_outbound_lan_ipv4() -> Result<Ipv4Addr, ProtocolError> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|err| ProtocolError::LanIpDetectionFailed(format!("UDP bind failed: {err}")))?;
    socket.connect("198.51.100.1:80").map_err(|err| {
        ProtocolError::LanIpDetectionFailed(format!("UDP route lookup failed: {err}"))
    })?;
    let local_addr = socket.local_addr().map_err(|err| {
        ProtocolError::LanIpDetectionFailed(format!("failed to read local UDP address: {err}"))
    })?;
    match local_addr {
        SocketAddr::V4(v4) => validate_lan_ipv4(*v4.ip()),
        SocketAddr::V6(_) => Err(ProtocolError::LanIpDetectionFailed(
            "outbound route resolved to IPv6 instead of IPv4".to_owned(),
        )),
    }
}

fn parse_explicit_ws_url(raw: &str) -> Result<Url, ProtocolError> {
    let parsed = Url::parse(raw).map_err(|err| ProtocolError::InvalidWebSocketUrl {
        url: raw.to_owned(),
        reason: err.to_string(),
    })?;
    if !matches!(parsed.scheme(), "ws" | "wss") {
        return Err(ProtocolError::InvalidWebSocketUrl {
            url: raw.to_owned(),
            reason: format!(
                "unsupported scheme `{}` (expected `ws` or `wss`)",
                parsed.scheme()
            ),
        });
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(ProtocolError::InvalidWebSocketUrl {
            url: raw.to_owned(),
            reason: "missing WebSocket host".to_owned(),
        });
    }
    Ok(parsed)
}

fn build_lan_ws_url(ip: Ipv4Addr, port: u16) -> Result<Url, ProtocolError> {
    let valid_ip = validate_lan_ipv4(ip)?;
    let raw = format!("ws://{valid_ip}:{port}{DEFAULT_WS_PATH}");
    Url::parse(&raw).map_err(|err| ProtocolError::InvalidWebSocketUrl {
        url: raw,
        reason: err.to_string(),
    })
}

fn validate_lan_ipv4(ip: Ipv4Addr) -> Result<Ipv4Addr, ProtocolError> {
    if ip.is_unspecified() || ip.is_loopback() {
        return Err(ProtocolError::LanIpDetectionFailed(format!(
            "detected unusable IPv4 address `{ip}`"
        )));
    }
    Ok(ip)
}
