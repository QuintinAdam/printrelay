//! Generic serial port enumeration and pluggable line-oriented [`PeripheralDriver`].

use crate::peripheral::{PeripheralDriver, PeripheralError, PeripheralEvent};
use crate::protocol::PeripheralCommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Information about a locally attached serial port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortInfo {
    pub path: String,
    pub description: Option<String>,
}

/// Configuration for a line-oriented serial peripheral device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortConfig {
    pub path: String,
    pub baud_rate: u32,
}

impl Default for SerialPortConfig {
    fn default() -> Self {
        Self {
            path: String::new(),
            baud_rate: 9600,
        }
    }
}

/// Returns `true` for macOS `/dev/tty.*` twins (preferring `/dev/cu.*`).
#[must_use]
pub fn is_macos_tty_twin(path: &str) -> bool {
    path.starts_with("/dev/tty.")
}

/// Enumerates locally attached serial ports, omitting macOS `/dev/tty.*` twins.
#[must_use]
pub fn list_serial_ports() -> Vec<SerialPortInfo> {
    #[cfg(feature = "serial")]
    {
        let mut ports: Vec<(bool, SerialPortInfo)> = serialport::available_ports()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| !is_macos_tty_twin(&p.port_name))
            .map(|p| {
                let (is_usb, description) = match p.port_type {
                    serialport::SerialPortType::UsbPort(info) => {
                        let text = [info.manufacturer, info.product]
                            .into_iter()
                            .flatten()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ");
                        (true, (!text.is_empty()).then_some(text))
                    }
                    _ => (false, None),
                };
                (
                    is_usb,
                    SerialPortInfo {
                        path: p.port_name,
                        description,
                    },
                )
            })
            .collect();
        ports.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        ports.into_iter().map(|(_, info)| info).collect()
    }
    #[cfg(not(feature = "serial"))]
    {
        Vec::new()
    }
}

/// Callback that converts one raw serial line into an optional [`PeripheralEvent`].
pub type LineParser = Arc<dyn Fn(&str) -> Option<PeripheralEvent> + Send + Sync>;

/// Generic line-oriented serial port peripheral driver.
pub struct SerialPortDriver {
    config: SerialPortConfig,
    parser: LineParser,
    events: Mutex<VecDeque<PeripheralEvent>>,
}

impl SerialPortDriver {
    #[must_use]
    pub fn new(config: SerialPortConfig, parser: LineParser) -> Self {
        Self {
            config,
            parser,
            events: Mutex::new(VecDeque::new()),
        }
    }

    #[must_use]
    pub fn config(&self) -> &SerialPortConfig {
        &self.config
    }

    /// Feeds a received line through the configured parser callback and queues any resulting event.
    pub fn ingest_line(&self, line: &str) -> bool {
        if let Some(event) = (self.parser)(line.trim()) {
            let mut guard = self
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.push_back(event);
            true
        } else {
            false
        }
    }
}

impl PeripheralDriver for SerialPortDriver {
    fn driver_id(&self) -> &'static str {
        "serial"
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["list_ports".to_string(), "status".to_string()]
    }

    fn execute(&self, cmd: &PeripheralCommand) -> Result<Value, PeripheralError> {
        match cmd.action.as_str() {
            "list_ports" => Ok(json!({ "ports": list_serial_ports() })),
            "status" => Ok(json!({
                "configured": !self.config.path.is_empty(),
                "path": self.config.path,
                "baud_rate": self.config.baud_rate,
            })),
            other => Err(PeripheralError::UnsupportedAction {
                driver: self.driver_id().to_string(),
                action: other.to_string(),
            }),
        }
    }

    fn poll_events(&self) -> Vec<PeripheralEvent> {
        let mut guard = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_macos_tty_twins() {
        assert!(is_macos_tty_twin("/dev/tty.usbmodem1101"));
        assert!(!is_macos_tty_twin("/dev/cu.usbmodem1101"));
        assert!(!is_macos_tty_twin("/dev/ttyACM0"));
        assert!(!is_macos_tty_twin("COM3"));
    }

    #[test]
    fn driver_ingests_lines_via_parser_callback() {
        let parser: LineParser = Arc::new(|line| {
            line.strip_prefix("WEIGHT:").map(|val| PeripheralEvent {
                driver: "serial".to_string(),
                event: "reading".to_string(),
                payload: json!({ "raw": val.trim() }),
            })
        });
        let driver = SerialPortDriver::new(
            SerialPortConfig {
                path: "/dev/cu.usbserial".to_string(),
                baud_rate: 9600,
            },
            parser,
        );
        assert!(!driver.ingest_line("NOISE"));
        assert!(driver.ingest_line("WEIGHT: 1.42 lb\n"));
        let events = driver.poll_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, "reading");
        assert_eq!(events[0].payload, json!({ "raw": "1.42 lb" }));
    }
}
