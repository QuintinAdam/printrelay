//! **PrintRelay** background hardware and printing agent.

pub mod ipc;
pub mod service;
pub mod state;
pub mod worker;

pub use ipc::{IpcInfo, IpcServerHandle, spawn_ipc_server};
pub use state::{
    AgentState, StationConfig, StatusSnapshot, TransportSelection, now_epoch_secs,
    resolve_configured_lan_target, write_secret_file_atomically,
};
pub use worker::{WorkerConfig, WorkerHandles, spawn_workers};
