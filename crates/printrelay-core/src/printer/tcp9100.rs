//! Direct private-LAN TCP 9100 printer validation, probing, and raw byte transmission.
//!
//! Only RFC 1918 private IPv4 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) and IPv6
//! unique local addresses (`fc00::/7`) on ports `9100..=9109` are accepted.

use crate::printer::PrinterError;
use crate::protocol::{DiscoveredPrinter, PrinterConnection, PrinterState};
use std::io::Write as _;
use std::net::{IpAddr, Ipv6Addr, Shutdown, SocketAddr, TcpStream};
use std::ops::RangeInclusive;
use std::str::FromStr;
use std::time::Duration;

pub const DEFAULT_TCP9100_PORT: u16 = 9100;
/// Allowed raw TCP printer ports (`9100..=9109`).
pub const ALLOWED_TCP9100_PORTS: RangeInclusive<u16> = 9100..=9109;

/// Result of classifying a printer name as a direct LAN TCP 9100 target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tcp9100TargetParse {
    /// Not a TCP/IP printer target (for example, an OS spooler or CUPS queue name).
    NotTcpTarget,
    /// Looks like a TCP/IP target, but failed address, port, or syntax validation.
    Rejected,
    /// Valid private-LAN socket address on an allowed printer port.
    Valid(SocketAddr),
}

/// Returns `true` only for RFC 1918 private IPv4 and IPv6 ULA (`fc00::/7`) addresses.
#[must_use]
pub const fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 10 || (a == 172 && b >= 16 && b <= 31) || (a == 192 && b == 168)
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Returns `true` when `addr` is an allowed private-LAN IP on ports `9100..=9109`.
#[must_use]
pub fn is_allowed_tcp9100_addr(addr: SocketAddr) -> bool {
    is_allowed_lan_ip(addr.ip()) && ALLOWED_TCP9100_PORTS.contains(&addr.port())
}

/// Classifies `target` as valid private-LAN TCP 9100, rejected TCP/IP target, or OS queue name.
#[must_use]
pub fn classify_tcp9100_target(target: &str) -> Tcp9100TargetParse {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Tcp9100TargetParse::NotTcpTarget;
    }

    let (endpoint, explicit_tcp_scheme) = if let Some(rest) = strip_scheme_prefix(trimmed, "tcp://")
        .or_else(|| strip_scheme_prefix(trimmed, "lan9100://"))
    {
        (rest.trim(), true)
    } else if trimmed.contains("://") {
        // Non-TCP schemes (http://, https://, ipp://, etc.) are rejected as direct TCP 9100 targets.
        return Tcp9100TargetParse::Rejected;
    } else {
        (trimmed, false)
    };

    if endpoint.is_empty() || endpoint.contains('/') || endpoint.contains(char::is_whitespace) {
        return if explicit_tcp_scheme {
            Tcp9100TargetParse::Rejected
        } else {
            Tcp9100TargetParse::NotTcpTarget
        };
    }

    let parsed = if let Ok(addr) = SocketAddr::from_str(endpoint) {
        Some(addr)
    } else if let Some(inner_v6) = endpoint.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Ipv6Addr::from_str(inner_v6)
            .ok()
            .map(|ipv6| SocketAddr::new(IpAddr::V6(ipv6), DEFAULT_TCP9100_PORT))
    } else if let Ok(ip) = IpAddr::from_str(endpoint) {
        Some(SocketAddr::new(ip, DEFAULT_TCP9100_PORT))
    } else {
        None
    };

    match parsed {
        Some(addr) if is_allowed_tcp9100_addr(addr) => Tcp9100TargetParse::Valid(addr),
        Some(_) => Tcp9100TargetParse::Rejected,
        None if explicit_tcp_scheme => Tcp9100TargetParse::Rejected,
        None => Tcp9100TargetParse::NotTcpTarget,
    }
}

/// Parses a validated private-LAN TCP 9100 target into a [`SocketAddr`].
#[must_use]
pub fn parse_tcp9100_target(target: &str) -> Option<SocketAddr> {
    match classify_tcp9100_target(target) {
        Tcp9100TargetParse::Valid(addr) => Some(addr),
        Tcp9100TargetParse::NotTcpTarget | Tcp9100TargetParse::Rejected => None,
    }
}

fn strip_scheme_prefix<'a>(value: &'a str, scheme: &str) -> Option<&'a str> {
    let prefix = value.get(..scheme.len())?;
    prefix
        .eq_ignore_ascii_case(scheme)
        .then_some(&value[scheme.len()..])
}

/// Probes whether a TCP 9100 printer accepts a TCP connection within `timeout`.
#[must_use]
pub fn probe_tcp9100(addr: SocketAddr, timeout: Duration) -> PrinterState {
    match TcpStream::connect_timeout(&addr, timeout) {
        Ok(stream) => {
            let _ = stream.shutdown(Shutdown::Both);
            PrinterState::Online
        }
        Err(_) => PrinterState::Offline,
    }
}

/// Sends raw bytes directly to a validated LAN TCP 9100 socket.
///
/// # Errors
/// Returns [`PrinterError::InvalidPayload`] if `bytes` is empty, or [`PrinterError::Network`]
/// if connecting or writing fails. Returned errors omit socket details to avoid port probing.
pub fn send_raw_tcp9100(
    addr: SocketAddr,
    bytes: &[u8],
    connect_timeout: Duration,
    write_timeout: Duration,
) -> Result<(), PrinterError> {
    if bytes.is_empty() {
        return Err(PrinterError::InvalidPayload(
            "cannot send empty raw payload to TCP 9100 printer".to_string(),
        ));
    }

    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout).map_err(|err| {
        tracing::warn!(printer = %addr, error = %err, "failed to connect to LAN printer");
        PrinterError::Network("could not connect to LAN printer".to_string())
    })?;

    stream.set_nodelay(true).map_err(|err| {
        tracing::warn!(printer = %addr, error = %err, "failed to set TCP_NODELAY");
        PrinterError::Network("could not send print data to LAN printer".to_string())
    })?;

    stream
        .set_write_timeout(Some(write_timeout))
        .map_err(|err| {
            tracing::warn!(printer = %addr, error = %err, "failed to set write timeout");
            PrinterError::Network("could not send print data to LAN printer".to_string())
        })?;

    stream.write_all(bytes).map_err(|err| {
        tracing::warn!(printer = %addr, error = %err, "failed to write raw bytes");
        PrinterError::Network("could not send print data to LAN printer".to_string())
    })?;

    stream.flush().map_err(|err| {
        tracing::warn!(printer = %addr, error = %err, "failed to flush raw bytes");
        PrinterError::Network("could not send print data to LAN printer".to_string())
    })?;

    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

/// Probes a configured TCP 9100 target and builds a [`DiscoveredPrinter`] entry if valid.
#[must_use]
pub fn probe_discovered_printer(
    target: &str,
    display_name: Option<&str>,
    timeout: Duration,
) -> Option<DiscoveredPrinter> {
    let addr = parse_tcp9100_target(target)?;
    let state = probe_tcp9100(addr, timeout);
    let trimmed = target.trim();
    let label = display_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("LAN Printer ({addr})"), str::to_string);
    Some(DiscoveredPrinter {
        name: trimmed.to_string(),
        display_name: label,
        state,
        is_default: false,
        is_thermal: true,
        connection: PrinterConnection::Lan9100,
        bins: Vec::new(),
        papers: vec!["80mm".to_string()],
        spooler_error: None,
        drawer_open: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_rfc1918_and_ipv6_ula_on_printer_ports() {
        assert!(parse_tcp9100_target("tcp://10.0.0.5:9100").is_some());
        assert!(parse_tcp9100_target("tcp://172.16.4.20:9101").is_some());
        assert!(parse_tcp9100_target("tcp://172.31.255.254:9109").is_some());
        assert!(parse_tcp9100_target("lan9100://192.168.1.50").is_some());
        assert!(parse_tcp9100_target("192.168.1.50:9100").is_some());
        assert!(parse_tcp9100_target("tcp://[fd00::1]:9100").is_some());
        assert!(parse_tcp9100_target("[fc00::42]").is_some());
    }

    #[test]
    fn rejects_ssrf_targets_and_disallowed_ports_or_schemes() {
        for bad in [
            "tcp://127.0.0.1:9100",
            "tcp://[::1]:9100",
            "tcp://169.254.169.254:9100",
            "tcp://[fe80::1]:9100",
            "tcp://0.0.0.0:9100",
            "tcp://8.8.8.8:9100",
            "tcp://172.15.0.1:9100",
            "tcp://172.32.0.1:9100",
            "tcp://[::ffff:192.168.1.1]:9100",
            "tcp://192.168.1.50:80",
            "tcp://192.168.1.50:9099",
            "tcp://192.168.1.50:9110",
            "tcp://192.168.1.50:22",
            "tcp://printer.local:9100",
            "http://192.168.1.50:9100",
            "https://example.com",
            "ipp://192.168.1.50/ipp/print",
        ] {
            assert_eq!(
                classify_tcp9100_target(bad),
                Tcp9100TargetParse::Rejected,
                "expected rejection for {bad}"
            );
            assert_eq!(parse_tcp9100_target(bad), None);
        }
    }

    #[test]
    fn treats_regular_queue_names_as_non_tcp_targets() {
        assert_eq!(
            classify_tcp9100_target("Brother_HL_L5200DW"),
            Tcp9100TargetParse::NotTcpTarget
        );
        assert_eq!(
            classify_tcp9100_target("Counter Thermal Printer"),
            Tcp9100TargetParse::NotTcpTarget
        );
        assert_eq!(
            classify_tcp9100_target("  "),
            Tcp9100TargetParse::NotTcpTarget
        );
    }

    #[test]
    fn rejects_empty_raw_payload_before_connecting() {
        let addr: SocketAddr = "192.168.1.50:9100".parse().expect("addr");
        let err = send_raw_tcp9100(
            addr,
            &[],
            Duration::from_millis(50),
            Duration::from_millis(50),
        )
        .expect_err("empty payload must fail");
        assert!(matches!(err, PrinterError::InvalidPayload(_)));
    }
}
