# Migrating from PrintNode

PrintRelay is built as a clean, drop-in, self-hosted replacement for per-station PrintNode subscriptions.

## PrintNode vs. PrintRelay

| Capability | PrintNode | PrintRelay |
| --- | --- | --- |
| Pricing | Per-station monthly SaaS fee | Free & MIT-licensed (self-hosted) |
| Source & Protocol | Closed proprietary | Open wire protocol (`spec/`), Rust, Rails, TS |
| Offline Queue | Limited | Persistent WAL SQLite queue (idempotent by ID) |
| Real-time Delivery | Proprietary client | Generic WebSocket + ActionCable + 45s polling |
| Linux / Raspberry Pi | Limited | First-class CUPS/IPP + `systemd --user` |
| CI & Dev Testing | Requires mock accounts/hardware | Built-in `--mock-printer` & conformance CLI |
| Peripherals | Basic raw bytes | Extensible `PeripheralDriver` (drawer + serial) |

## Using `PrintRelay::Compat::PrintNode` in Rails

Replace your `PrintNode::Client#create_printjob` calls with the built-in compatibility adapter:

```ruby
# Before (PrintNode):
# client = PrintNode::Client.new(PrintNode::Auth.new(api_key))
# client.create_printjob(job, { bin: "Tray 2", paper: "Letter", rotate: 0, fit_to_page: true })

# After (PrintRelay):
PrintRelay::Compat::PrintNode.create_printjob(
  {
    station_id: station.id,
    printer: "Brother HL-L5200DW",
    title: "Order Ticket #1042",
    content_type: "pdf_uri",
    content: "https://app.example.com/tickets/1042.pdf?token=..."
  },
  { bin: "Tray 2", paper: "Letter", rotate: 0, fit_to_page: true }
)
```

Supported `content_type` values: `"pdf_uri"`, `"pdf_base64"`, `"raw_base64"`.
Supported options: `bin`, `paper`, `rotate`, `fit_to_page`, `copies`, `drawer_pulse`.
