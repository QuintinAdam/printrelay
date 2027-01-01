# What You Can Do With PrintRelay

If you have ever tried to print receipts, shipping labels, or order tickets from a web app, you already know why browser printing breaks down:

- Users have to click through a **pop-up print dialog** every single time.
- The browser **cannot automatically pick Tray 2**, switch between a 4×6 label printer and a letter-size laser printer, or **remember paper sizes**.
- A web page **cannot kick open a cash drawer**, send raw thermal printer commands, or talk to a USB/serial device.
- **Nothing prints automatically** when a new online order arrives if nobody has a browser tab open.
- Your app has **no idea** whether the printer is online, offline, jammed, or out of paper.

**PrintRelay solves all of that in one small, free, self-hosted package.**

---

## How It Works in 3 Plain Steps

1. **Pair a computer once.** Install the lightweight `printrelay-agent` helper on a Windows PC, Mac, Linux desktop, or Raspberry Pi next to the printers. Type in a 6-character code from your web app (like `K7P-4M9`).
2. **Your web app sees every printer automatically.** It immediately receives each printer's name, paper trays/bins, supported paper sizes, and live `online` / `offline` / `out_of_paper` status.
3. **Send a print job with one line of code.** Paper comes out silently in seconds — no browser dialogs, no clicking "OK." If the Wi-Fi blinks or the roll runs out, PrintRelay holds the job safely and prints it once the printer recovers (without printing duplicates).

---

## Real-World Things You Can Build With PrintRelay

### 1. POS & Retail Counters
Print crisp 80mm thermal receipts the instant a checkout completes, and pop the RJ-11 cash drawer (`Pin 2` or `Pin 5`) automatically on cash sales. On compatible network receipt printers, PrintRelay can even watch the drawer sensor so your app knows if a drawer was left open.

### 2. Restaurants, Cafes, Florists & Bakeries
When an online order comes in at 8:00 AM, your backend sends a PDF or raw receipt job directly to the kitchen, bar, or workroom printer — **even if the browser is closed.** If the printer runs out of paper mid-rush, PrintRelay holds the waiting tickets and surfaces a clear `out_of_paper` alert in your dashboard instead of silently losing orders.

### 3. E-commerce, Fulfillment & Warehouses
From a single "Ship Order" click in your web app:
- Send a **4×6 ZPL/EPL shipping label** straight to a Zebra thermal label printer.
- Send the **PDF packing slip** to **Tray 2** of an office laser printer.
- Send the **invoice** to **Tray 1** on plain paper.

### 4. Clinics, Front Desks & Field Offices
Silently print intake forms, visit summaries, appointment sheets, or badges with exact orientation, scaling (`fit_to_page`), and tray selection across Windows, macOS, and Linux computers.

### 5. Multi-Tenant SaaS Platforms
Building software for *other* businesses (a POS platform, booking tool, ERP, or storefront builder)? Give every customer a self-serve **"Pair Printer"** button right inside your own app, using your own branding and zero per-station monthly fees.

### 6. Desktop Apps (Electron / Tauri) & Raspberry Pi Print Boxes
- Wrapping your web app in **Electron or Tauri**? Embed `printrelay-agent` and use `@printrelay/protocol` so printing works instantly over a secure local connection (`127.0.0.1`) — only allowing your own trusted app URL.
- Want a cheap **dedicated print server** in a back room? Plug a Raspberry Pi into your USB or LAN printers, install `printrelay-agent` as a `systemd --user` service, and control every printer from the cloud.

---

## Which Piece Do I Actually Need?

You do **not** have to understand Rust, SQLite, or low-level printer protocols to use PrintRelay. Pick the row that matches your project:

| What you have | What to use | Time to first print |
| --- | --- | --- |
| **A Ruby on Rails app** | `printrelay-rails` gem + `printrelay-agent` | ~2 minutes |
| **A Node, Python, Go, Elixir, PHP, or .NET app** | Implement 4 small REST endpoints (see `templates/node-express-backend/` or the README prompt) + `printrelay-agent` | ~15 minutes |
| **An Electron or Tauri desktop app** | `printrelay-agent` + `@printrelay/protocol` | ~10 minutes |
| **A Rust app or daemon** | Depend directly on `printrelay-core` | ~5 minutes |
| **No real printer on your desk yet** | Run `printrelay-agent --mock-printer` to test everything virtually | 10 seconds |

---

## Everyday Recipes

### Auto-print a PDF order ticket to Tray 2 (Rails)
```ruby
PrintRelay.print(
  station: station,
  printer: "Brother_HL_L5200DW",
  kind: "pdf_uri",
  title: "Order #1042",
  content_url: "https://app.example.com/orders/1042.pdf?token=signed",
  options: { bin: "Tray 2", paper: "Letter", fit_to_page: true }
)
```

### Print a thermal receipt & pop the cash drawer
```ruby
# 1. Print raw ESC/POS receipt
PrintRelay.print(
  station: station,
  printer: "EPSON_TM_m30III",
  kind: "raw_base64",
  title: "Receipt #1042",
  content: Base64.strict_encode64("\x1B@Thank you for your order!\n\n\x1DV\x00")
)

# 2. Pop the cash drawer on Pin 2
PrintRelay.kick_drawer(station: station, printer: "EPSON_TM_m30III", pulse: :pin2)
```

### Check whether a printer is ready before taking a sale
```ruby
if station.printer_online?("EPSON_TM_m30III")
  # Ready to print!
else
  # Show a clear warning to staff
  puts station.problems
end
```

### Test your whole flow with zero hardware
```bash
printrelay-agent printers --mock-printer --json
printrelay-agent serve --mock-printer --data-dir /tmp/printrelay-demo
```

---

## Ready to Try It?

- **Rails developers:** [Quick Start: Rails](Quick-Start-Rails)
- **Node / Python / Go / other stacks:** [Using from Node, Python & Other Stacks](Using-from-Node-Python-and-Other-Stacks)
- **Testing without hardware:** [Troubleshooting & Mock Testing](Troubleshooting-and-Mock-Testing)
- **How security & tokens work:** [Protocol & Security Model](Protocol-and-Security-Model)
