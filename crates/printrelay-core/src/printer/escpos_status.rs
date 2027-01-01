//! Real-time ESC/POS status query (`DLE EOT 1/2/4`) for thermal receipt printers.

use crate::protocol::{DiscoveredPrinter, PrinterState};
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

const DLE_EOT: [u8; 2] = [0x10, 0x04];

/// Parsed real-time status reported by an ESC/POS receipt printer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EscPosStatus {
    /// Printing halted because media ran out (`n=2` bit 5 or `n=4` bits 5/6).
    pub paper_end: bool,
    /// Media is nearly exhausted (`n=4` bits 2/3). Advisory only.
    pub paper_near_end: bool,
    /// Printer cover is open (`n=2` bit 2).
    pub cover_open: bool,
    /// Hardware error active (`n=2` bit 6).
    pub error: bool,
    /// Printer reports offline (`n=1` bit 3).
    pub offline: bool,
    /// Drawer kick connector pin 3 reads high (`n=1` bit 2).
    pub drawer_pin_high: bool,
}

impl EscPosStatus {
    /// True when printing right now cannot succeed.
    #[must_use]
    pub const fn blocks_printing(&self) -> bool {
        self.paper_end || self.cover_open || self.error
    }

    /// Concise human-readable problem summary, ordered by urgency.
    #[must_use]
    pub const fn problem(&self) -> Option<&'static str> {
        if self.paper_end {
            Some("Out of paper")
        } else if self.cover_open {
            Some("Cover is open")
        } else if self.error {
            Some("Printer error")
        } else if self.offline {
            Some("Printer is offline")
        } else if self.paper_near_end {
            Some("Paper is running low")
        } else {
            None
        }
    }

    /// Applies this status reading to a [`DiscoveredPrinter`] entry.
    pub fn apply_to(&self, printer: &mut DiscoveredPrinter) {
        if self.blocks_printing() || self.offline {
            printer.state = PrinterState::Error;
        } else {
            printer.state = PrinterState::Online;
        }
        printer.spooler_error = self.problem().map(str::to_string);
    }
}

/// True when `byte` matches the fixed `DLE EOT` reply bit pattern `0xx1xx10`.
#[must_use]
pub const fn is_status_byte(byte: u8) -> bool {
    byte & 0b1001_0011 == 0b0001_0010
}

/// Parses answers to `DLE EOT 1`, `DLE EOT 2`, and `DLE EOT 4`.
#[must_use]
pub fn parse_status(printer: Option<u8>, offline: Option<u8>, roll: Option<u8>) -> EscPosStatus {
    let printer = printer.filter(|b| is_status_byte(*b)).unwrap_or(0);
    let offline_cause = offline.filter(|b| is_status_byte(*b)).unwrap_or(0);
    let roll = roll.filter(|b| is_status_byte(*b)).unwrap_or(0);

    EscPosStatus {
        paper_end: offline_cause & 0b0010_0000 != 0 || roll & 0b0110_0000 != 0,
        paper_near_end: roll & 0b0000_1100 != 0,
        cover_open: offline_cause & 0b0000_0100 != 0,
        error: offline_cause & 0b0100_0000 != 0,
        offline: printer & 0b0000_1000 != 0,
        drawer_pin_high: printer & 0b0000_0100 != 0,
    }
}

/// Outcome of a single TCP 9100 `DLE EOT` status query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscPosQueryResult {
    Status(EscPosStatus),
    ConnectedNoEscPos,
    Unreachable,
}

impl EscPosQueryResult {
    #[must_use]
    pub const fn status(self) -> Option<EscPosStatus> {
        match self {
            Self::Status(status) => Some(status),
            Self::ConnectedNoEscPos | Self::Unreachable => None,
        }
    }
}

/// Queries a TCP 9100 endpoint with `DLE EOT 1/2/4` over one TCP connection.
#[must_use]
pub fn query_tcp9100(addr: SocketAddr, timeout: Duration) -> EscPosQueryResult {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
        return EscPosQueryResult::Unreachable;
    };
    if stream.set_read_timeout(Some(timeout)).is_err()
        || stream.set_write_timeout(Some(timeout)).is_err()
    {
        let _ = stream.shutdown(Shutdown::Both);
        return EscPosQueryResult::ConnectedNoEscPos;
    }
    let _ = stream.set_nodelay(true);

    let printer = ask(&mut stream, 1).filter(|b| is_status_byte(*b));
    if printer.is_none() {
        let _ = stream.shutdown(Shutdown::Both);
        return EscPosQueryResult::ConnectedNoEscPos;
    }
    let offline = ask(&mut stream, 2);
    let roll = ask(&mut stream, 4);
    let _ = stream.shutdown(Shutdown::Both);

    EscPosQueryResult::Status(parse_status(printer, offline, roll))
}

fn ask(stream: &mut TcpStream, n: u8) -> Option<u8> {
    stream.write_all(&[DLE_EOT[0], DLE_EOT[1], n]).ok()?;
    stream.flush().ok()?;
    let mut byte = [0_u8; 1];
    match stream.read(&mut byte) {
        Ok(1) => Some(byte[0]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PrinterConnection;

    const IDLE: u8 = 0b0001_0010; // 0x12

    fn sample_printer() -> DiscoveredPrinter {
        DiscoveredPrinter {
            name: "tcp://192.168.1.50:9100".to_string(),
            display_name: "Counter Receipt".to_string(),
            state: PrinterState::Online,
            is_default: false,
            is_thermal: true,
            connection: PrinterConnection::Lan9100,
            bins: Vec::new(),
            papers: vec!["80mm".to_string()],
            spooler_error: None,
            drawer_open: None,
        }
    }

    #[test]
    fn recognizes_fixed_status_bit_pattern() {
        assert!(is_status_byte(IDLE));
        assert!(is_status_byte(0x16));
        assert!(is_status_byte(0x72));
        assert!(!is_status_byte(0x00));
        assert!(!is_status_byte(0xFF));
        assert!(!is_status_byte(b'X'));
    }

    #[test]
    fn parses_idle_and_fault_flags() {
        let idle = parse_status(Some(IDLE), Some(IDLE), Some(IDLE));
        assert_eq!(idle, EscPosStatus::default());
        assert!(!idle.blocks_printing());

        let fault = parse_status(
            Some(IDLE | 0b0000_1100),
            Some(IDLE | 0b0110_0100),
            Some(IDLE | 0b0000_1100),
        );
        assert!(fault.paper_end);
        assert!(fault.cover_open);
        assert!(fault.error);
        assert!(fault.offline);
        assert!(fault.paper_near_end);
        assert!(fault.drawer_pin_high);
        assert_eq!(fault.problem(), Some("Out of paper"));
    }

    #[test]
    fn applies_status_to_printer_entry() {
        let mut entry = sample_printer();
        parse_status(Some(IDLE), Some(IDLE | 0b0010_0000), None).apply_to(&mut entry);
        assert_eq!(entry.state, PrinterState::Error);
        assert_eq!(entry.spooler_error.as_deref(), Some("Out of paper"));

        parse_status(Some(IDLE), Some(IDLE), Some(IDLE | 0b0000_1100)).apply_to(&mut entry);
        assert_eq!(entry.state, PrinterState::Online);
        assert_eq!(entry.spooler_error.as_deref(), Some("Paper is running low"));
    }

    #[test]
    fn ignores_invalid_bytes() {
        assert_eq!(
            parse_status(Some(0xFF), Some(0xAA), Some(0x01)),
            EscPosStatus::default()
        );
    }

    #[test]
    fn queries_local_fake_escpos_listener() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            for reply in [IDLE | 0b0000_0100, IDLE, IDLE | 0b0000_1100] {
                let mut cmd = [0u8; 3];
                sock.read_exact(&mut cmd).expect("read cmd");
                assert_eq!(&cmd[..2], &DLE_EOT);
                sock.write_all(&[reply]).expect("write reply");
                sock.flush().expect("flush");
            }
        });
        let res = query_tcp9100(addr, Duration::from_secs(2));
        handle.join().expect("join");
        let status = res.status().expect("status");
        assert!(status.drawer_pin_high);
        assert!(status.paper_near_end);
        assert!(!status.paper_end);
    }
}
