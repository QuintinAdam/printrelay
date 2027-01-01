//! CLI entrypoint for `printrelay-agent`.

use clap::{Parser, Subcommand, ValueEnum};
use printrelay_agent::state::{AgentState, StationConfig, TransportSelection, default_data_dir};
use printrelay_agent::worker::{
    DEFAULT_HEARTBEAT_INTERVAL_SECS, DEFAULT_POLL_INTERVAL_SECS, WorkerConfig, spawn_workers,
};
use printrelay_agent::{service, spawn_ipc_server};
use printrelay_core::logs::{LogBuffer, RingBufferLayer};
use printrelay_core::printer::{
    CompositePrinterBackend, PdfPrintJob, PrinterBackend, RawPrintJob, default_backend,
    mock::MockPrinterBackend,
};
use printrelay_core::protocol::{
    DiagnosticsPayload, DiagnosticsRequest, DrawerPulse, PairRequest, PrinterAttributes,
    current_protocol_arch, current_protocol_os,
};
use printrelay_core::vault::{FileVault, OsVault, TokenVault};
use printrelay_transport::{ConformanceRunner, HttpServerClient, ServerClient};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

#[derive(Debug, Parser)]
#[command(
    name = "printrelay-agent",
    version,
    about = "PrintRelay hardware & printing agent"
)]
struct Cli {
    /// Emit machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    /// Use the deterministic in-memory mock printer backend instead of the OS spooler.
    #[arg(long, global = true)]
    mock_printer: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TransportArg {
    Auto,
    Ws,
    Actioncable,
    Polling,
}

impl From<TransportArg> for TransportSelection {
    fn from(value: TransportArg) -> Self {
        match value {
            TransportArg::Auto => Self::Auto,
            TransportArg::Ws => Self::Ws,
            TransportArg::Actioncable => Self::Actioncable,
            TransportArg::Polling => Self::Polling,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PulseArg {
    Pin2,
    Pin5,
}

impl From<PulseArg> for DrawerPulse {
    fn from(value: PulseArg) -> Self {
        match value {
            PulseArg::Pin2 => Self::Pin2,
            PulseArg::Pin5 => Self::Pin5,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run the background daemon and loopback IPC server.
    Serve {
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 0)]
        ipc_port: u16,
        #[arg(long)]
        ipc_token: Option<String>,
        #[arg(long)]
        ipc_info_file: Option<PathBuf>,
        #[arg(long)]
        api_origin: Option<String>,
        #[arg(long, value_enum, default_value_t = TransportArg::Auto)]
        transport: TransportArg,
        #[arg(long, default_value_t = DEFAULT_HEARTBEAT_INTERVAL_SECS)]
        heartbeat_interval_secs: u64,
        #[arg(long, default_value_t = DEFAULT_POLL_INTERVAL_SECS)]
        poll_interval_secs: u64,
        #[arg(long)]
        use_file_vault: bool,
    },
    /// Pair this station with a PrintRelay v1 server.
    Pair {
        #[arg(long)]
        server: String,
        #[arg(long)]
        code: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        use_file_vault: bool,
    },
    /// Revoke and clear local pairing state.
    Unpair {
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        use_file_vault: bool,
    },
    /// List locally discovered printers and capabilities.
    Printers,
    /// Submit a PDF or raw ESC/POS/ZPL file directly to a printer.
    Print {
        #[arg(long)]
        printer: String,
        #[arg(long, conflicts_with = "raw")]
        pdf: Option<PathBuf>,
        #[arg(long, conflicts_with = "pdf")]
        raw: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        bin: Option<String>,
        #[arg(long)]
        paper: Option<String>,
        #[arg(long)]
        copies: Option<u32>,
    },
    /// Cash drawer controls.
    Drawer {
        #[command(subcommand)]
        action: DrawerCommands,
    },
    /// Install, remove, or inspect the OS background service.
    Service {
        #[command(subcommand)]
        action: ServiceCommands,
    },
    /// Run protocol conformance checks against a live PrintRelay v1 server.
    Conformance {
        #[arg(long)]
        server: String,
        #[arg(long)]
        pairing_code: Option<String>,
    },
    /// Collect a redacted diagnostic bundle.
    Diagnostics {
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum DrawerCommands {
    /// Send an ESC/POS drawer kick pulse to a receipt printer.
    Kick {
        #[arg(long)]
        printer: String,
        #[arg(long, value_enum, default_value_t = PulseArg::Pin2)]
        pulse: PulseArg,
    },
}

#[derive(Debug, Subcommand)]
enum ServiceCommands {
    Install {
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
    Uninstall,
    Status,
}

fn select_backend(mock_printer: bool) -> Arc<dyn PrinterBackend> {
    if mock_printer {
        Arc::new(MockPrinterBackend::default())
    } else {
        default_backend()
    }
}

fn select_vault(use_file_vault: bool) -> Box<dyn TokenVault> {
    if use_file_vault {
        Box::new(FileVault)
    } else {
        Box::new(OsVault::default())
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let logs = LogBuffer::default();
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(RingBufferLayer::new(logs.clone()))
        .try_init();

    let code = match run(cli, logs).await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            1
        }
    };
    std::process::exit(code);
}

async fn run(cli: Cli, logs: LogBuffer) -> Result<i32, String> {
    let json_out = cli.json;
    let mock_printer = cli.mock_printer;

    match cli.command {
        Commands::Serve {
            data_dir,
            ipc_port,
            ipc_token,
            ipc_info_file,
            api_origin,
            transport,
            heartbeat_interval_secs,
            poll_interval_secs,
            use_file_vault,
        } => {
            let dir = data_dir.unwrap_or_else(default_data_dir);
            let backend = select_backend(mock_printer);
            let state = AgentState::open(dir, backend, use_file_vault, transport.into(), logs)
                .map_err(|e| e.to_string())?;
            if let Some(origin) = api_origin {
                let mut cfg = state.snapshot_config();
                cfg.api_origin = Some(origin.trim().trim_end_matches('/').to_string());
                state.save_config(cfg)?;
            }

            let ipc = spawn_ipc_server(Arc::clone(&state), ipc_port, ipc_token, ipc_info_file)
                .await
                .map_err(|e| e.to_string())?;
            let workers = spawn_workers(
                Arc::clone(&state),
                WorkerConfig {
                    heartbeat_interval: Duration::from_secs(heartbeat_interval_secs.max(1)),
                    poll_interval: Duration::from_secs(poll_interval_secs.max(1)),
                },
            );

            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ipc.info).map_err(|e| e.to_string())?
                );
            } else {
                eprintln!("printrelay-agent listening on http://{}", ipc.addr);
            }

            let _ = tokio::signal::ctrl_c().await;
            workers.shutdown().await;
            ipc.shutdown().await;
            Ok(0)
        }
        Commands::Pair {
            server,
            code,
            name,
            data_dir,
            use_file_vault,
        } => {
            let dir = data_dir.unwrap_or_else(default_data_dir);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let origin = server.trim().trim_end_matches('/').to_string();
            let client = HttpServerClient::new(&origin).map_err(|e| e.to_string())?;
            let req = PairRequest {
                pairing_code: code,
                name: name.unwrap_or_else(|| "PrintRelay Station".to_string()),
                os: current_protocol_os().to_string(),
                arch: current_protocol_arch().to_string(),
                app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                background_printing: true,
            };
            let resp = client.pair(&req).await.map_err(|e| e.to_string())?;
            let vault = select_vault(use_file_vault);
            let mut cfg = StationConfig::load(&dir, vault.as_ref());
            cfg.api_origin = Some(origin);
            cfg.station_id = Some(resp.station_id.clone());
            cfg.station_token = Some(resp.station_token);
            cfg.cable_url = resp.cable_url;
            cfg.ws_url = resp.ws_url;
            cfg.transport = resp.transport;
            cfg.account = resp.account.clone();
            cfg.save(&dir, vault.as_ref())?;

            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "station_id": resp.station_id,
                        "account": resp.account,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                println!("Paired station {}", resp.station_id);
            }
            Ok(0)
        }
        Commands::Unpair {
            data_dir,
            use_file_vault,
        } => {
            let dir = data_dir.unwrap_or_else(default_data_dir);
            let vault = select_vault(use_file_vault);
            let cfg = StationConfig::load(&dir, vault.as_ref());
            if let (Some(origin), Some(token)) =
                (cfg.api_origin.as_deref(), cfg.station_token.as_deref())
                && let Ok(client) = HttpServerClient::new(origin)
            {
                let _ = client.unpair(token).await;
            }
            if let Some(id) = cfg.station_id.as_deref() {
                vault.forget(id);
            }
            let cleared = StationConfig {
                lan_printers: cfg.lan_printers,
                ..StationConfig::default()
            };
            cleared.save(&dir, vault.as_ref())?;
            if json_out {
                println!(r#"{{"ok":true}}"#);
            } else {
                println!("Unpaired station");
            }
            Ok(0)
        }
        Commands::Printers => {
            let backend = CompositePrinterBackend::new(select_backend(mock_printer), Vec::new());
            let printers = backend.list_printers().map_err(|e| e.to_string())?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&printers).map_err(|e| e.to_string())?
                );
            } else {
                for p in printers {
                    let def = if p.is_default { " (default)" } else { "" };
                    println!("{}{} [{:?}]", p.name, def, p.state);
                }
            }
            Ok(0)
        }
        Commands::Print {
            printer,
            pdf,
            raw,
            title,
            bin,
            paper,
            copies,
        } => {
            let backend = CompositePrinterBackend::new(select_backend(mock_printer), Vec::new());
            let job_title = title.unwrap_or_else(|| "PrintRelay CLI Job".to_string());
            if let Some(path) = pdf {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                backend
                    .print_pdf(&PdfPrintJob {
                        title: job_title,
                        printer_name: printer,
                        pdf_bytes: bytes,
                        options: PrinterAttributes {
                            bin,
                            paper,
                            copies,
                            ..PrinterAttributes::default()
                        },
                    })
                    .map_err(|e| e.to_string())?;
            } else if let Some(path) = raw {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                backend
                    .print_raw(&RawPrintJob {
                        title: job_title,
                        printer_name: printer,
                        raw_bytes: bytes,
                    })
                    .map_err(|e| e.to_string())?;
            } else {
                return Err("specify either --pdf <FILE> or --raw <FILE>".to_string());
            }
            if json_out {
                println!(r#"{{"ok":true}}"#);
            } else {
                println!("Print job submitted");
            }
            Ok(0)
        }
        Commands::Drawer {
            action: DrawerCommands::Kick { printer, pulse },
        } => {
            let pulse: DrawerPulse = pulse.into();
            let backend = CompositePrinterBackend::new(select_backend(mock_printer), Vec::new());
            backend
                .print_raw(&RawPrintJob {
                    title: "Drawer Kick".to_string(),
                    printer_name: printer.clone(),
                    raw_bytes: pulse.escpos_bytes().to_vec(),
                })
                .map_err(|e| e.to_string())?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "printer_name": printer,
                        "pulse": pulse,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                println!("Drawer kick sent to {printer}");
            }
            Ok(0)
        }
        Commands::Service { action } => {
            let status = match action {
                ServiceCommands::Install { data_dir } => {
                    let dir = data_dir.unwrap_or_else(default_data_dir);
                    service::install(&dir).map_err(|e| e.to_string())?
                }
                ServiceCommands::Uninstall => service::uninstall().map_err(|e| e.to_string())?,
                ServiceCommands::Status => service::status().map_err(|e| e.to_string())?,
            };
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "{} ({}): installed={}, running={}",
                    status.identifier, status.platform, status.installed, status.running
                );
            }
            Ok(0)
        }
        Commands::Conformance {
            server,
            pairing_code,
        } => {
            let runner =
                ConformanceRunner::new(&server, pairing_code).map_err(|e| e.to_string())?;
            let report = runner.run().await;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                for check in &report.checks {
                    let badge = if check.passed {
                        "PASS"
                    } else if check.skipped {
                        "SKIP"
                    } else {
                        "FAIL"
                    };
                    println!("[{badge}] {} — {}", check.name, check.detail);
                }
                println!(
                    "Summary: {} passed, {} failed, {} skipped",
                    report.passed_count(),
                    report.failed_count(),
                    report.skipped_count()
                );
            }
            Ok(if report.all_passed() { 0 } else { 1 })
        }
        Commands::Diagnostics { data_dir, output } => {
            let _dir = data_dir.unwrap_or_else(default_data_dir);
            let backend = CompositePrinterBackend::new(select_backend(mock_printer), Vec::new());
            let printers = backend.list_printers().unwrap_or_default();
            let diag = DiagnosticsRequest {
                summary: Some("CLI diagnostics export".to_string()),
                payload: DiagnosticsPayload {
                    app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                    agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                    os: Some(current_protocol_os().to_string()),
                    printers,
                    recent_logs: logs.snapshot(),
                    extra: serde_json::Map::new(),
                },
            };
            let rendered = serde_json::to_string_pretty(&diag).map_err(|e| e.to_string())?;
            if let Some(out_path) = output {
                std::fs::write(&out_path, &rendered).map_err(|e| e.to_string())?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "ok": true,
                            "output": out_path,
                        }))
                        .map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Wrote diagnostics to {}", out_path.display());
                }
            } else {
                println!("{rendered}");
            }
            Ok(0)
        }
    }
}
