# Migrating from Cloud Print Services

PrintRelay is built as a clean, drop-in, self-hosted bridge for replacing hosted per-station cloud printing SaaS subscriptions.

## Hosted Cloud Print SaaS vs. PrintRelay

| Capability | Hosted Per-Station Cloud Print | PrintRelay |
| --- | --- | --- |
| Pricing | Per-station monthly SaaS fee | Free & MIT-licensed (self-hosted) |
| Source & Protocol | Closed proprietary | Open wire protocol (`spec/`), Rust, Rails, TS |
| Offline Queue | Limited | Persistent WAL SQLite queue (idempotent by ID) |
| Real-time Delivery | Proprietary client | Generic WebSocket + ActionCable + 45s polling |
| Linux / Raspberry Pi | Limited | First-class CUPS/IPP + `systemd --user` |
| CI & Dev Testing | Requires mock accounts/hardware | Built-in `--mock-printer` & conformance CLI |
| Peripherals | Basic raw bytes | Extensible `PeripheralDriver` (drawer + serial) |

## Using `PrintRelay::Compat::CloudPrintAdapter` in Rails

Replace legacy cloud-print client calls with the built-in compatibility adapter:

```ruby
client = PrintRelay::Compat::CloudPrintAdapter.new(default_station: station)
client.create_printjob(
  {
    printerId: "#{station.id}::Brother_HL_L5200DW",
    title: "Order Ticket #1042",
    contentType: "pdf_uri",
    content: "https://app.example.com/tickets/1042.pdf?token=..."
  },
  { bin: "Tray 2", paper: "Letter", rotate: 0, fit_to_page: true }
)
```

Supported `contentType` values: `"pdf_uri"`, `"pdf_base64"`, `"raw_base64"`.
Supported options: `bin`, `paper`, `rotate`, `fit_to_page`, `copies`.
