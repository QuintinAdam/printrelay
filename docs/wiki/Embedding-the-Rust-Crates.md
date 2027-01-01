# Embedding the Rust Crates

Downstream Rust apps (Tauri, Dioxus, Electron sidecars, or custom print daemons) can depend directly on `printrelay-core` and `printrelay-transport` without spawning a subprocess.

## Minimal `Cargo.toml` Dependency

```toml
[dependencies]
printrelay-core = { version = "0.1", default-features = false, features = ["cups", "tcp9100", "mock"] }
printrelay-transport = { version = "0.1", default-features = false, features = ["ws"] }
```

### Feature Flags (`printrelay-core`)

| Feature | Default | Description |
| --- | --- | --- |
| `win32` | Yes | Windows Win32 GDI/XPS spooler backend & status bitmasks |
| `cups` | Yes | macOS & Linux CUPS / IPP backend (`lp`, `lpstat`, `lpoptions`) |
| `tcp9100` | Yes | Private-LAN TCP 9100 raw printing & ESC/POS `DLE EOT` status |
| `sqlite-queue` | Yes | Bundled `rusqlite` WAL idempotent job queue |
| `mock` | Yes | Deterministic `MockPrinterBackend` for tests & CI |
| `pdfium` | No | Optional PDF rasterization via `pdfium-render` on Windows |
| `serial` | No | USB/serial port enumeration & framed line reader |
| `keychain` | No | macOS Keychain secret storage (`security-framework`) |
| `dpapi` | No | Windows DPAPI secret storage (`CryptProtectData`) |

## Using `PrinterBackend`

```rust
use printrelay_core::printer::{default_backend, RawPrintJob};

let backend = default_backend();
let printers = backend.list_printers()?;
println!("Discovered {} printers via {}", printers.len(), backend.backend_name());

backend.print_raw(&RawPrintJob {
    title: "Test Receipt".into(),
    printer_name: "tcp://192.168.1.50:9100".into(),
    raw_bytes: b"\x1B@Hello PrintRelay!\n\n\x1DV\x00".to_vec(),
})?;
```

## Using `PeripheralDriver`

Register custom barcode scanners, weight scales, or Caller ID parsers alongside the built-in `CashDrawerDriver` using `PeripheralRegistry`.

## Custom `RealtimeTransport`

Implement the `RealtimeTransport` trait in `printrelay-transport` to support Pusher, SSE, NATS, MQTT, or Redis Pub/Sub without modifying `printrelay-core` or `printrelay-agent`.
