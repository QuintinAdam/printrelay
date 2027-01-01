# Printers, Thermal, ZPL & Peripherals

PrintRelay supports standard office PDF printers, thermal receipt printers, shipping label printers, cash drawers, and serial peripherals across Windows, macOS, and Linux.

## Supported Printer Backends

| Backend | OS | Formats | Discovery |
| --- | --- | --- | --- |
| `WindowsWin32Backend` | Windows | PDF (XPS/GDI + optional `pdfium`), RAW | Trays/bins, paper sizes, spooler status bitmasks |
| `UnixCupsBackend` | macOS & Linux | PDF, RAW (`-o raw`) | `lpstat` + concurrent `lpoptions` with TTL cache |
| `tcp9100` | All | RAW (ESC/POS, ZPL, EPL) | Private-LAN TCP probe + `DLE EOT 1/2/4` real-time status |
| `MockPrinterBackend` | All | PDF & RAW (recorded) | Simulated online/offline/out-of-paper states |

## ESC/POS Real-Time Status (`DLE EOT`)

For LAN TCP 9100 receipt printers, PrintRelay queries `DLE EOT 1`, `DLE EOT 2`, and `DLE EOT 4` to detect:
- Out of paper (`paper_end`)
- Paper running low (`paper_near_end`)
- Cover open (`cover_open`)
- Cutter jam / hardware error (`error`)
- Offline status (`offline`)
- Cash drawer sensor pin state (`drawer_pin_high`)

When a job hits `out_of_paper` or `printer_offline`, `printrelay-agent` holds the job in SQLite and reports it under `diagnostics.held_jobs` on heartbeats, automatically retrying and printing once the printer recovers.

## Cash Drawers

- **Pin 2 pulse:** `1B 70 00 19 FA` (`"pin2"`)
- **Pin 5 pulse:** `1B 70 01 19 FA` (`"pin5"`)
- **Sensor polarity learning:** `DrawerWatch` reads `DLE EOT 1` bit 2 right after a drawer kick and learns which pin level means "open" the first time the reading flips (drawer shut), saving it to `drawer.json`. Printers without a wired drawer sensor never trigger false alarms.

## Serial Devices

Build with `--features serial` to enumerate USB/serial ports (`COM3`, `/dev/cu.usbmodem*`, `/dev/ttyACM0`) and attach custom line-based parsers (barcode scanners, weight scales, Caller ID boxes) via `SerialPortDriver`. macOS duplicate `/dev/tty.*` twins are automatically filtered out.
