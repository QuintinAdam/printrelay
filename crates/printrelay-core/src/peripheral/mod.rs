//! Pluggable hardware peripheral driver trait and registry.

pub mod drawer;
pub mod serial;

use crate::protocol::PeripheralCommand;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use thiserror::Error;

/// Error returned by a [`PeripheralDriver`] when executing a command.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PeripheralError {
    #[error("peripheral driver not found: {0}")]
    NotFound(String),
    #[error("unsupported action `{action}` for driver `{driver}`")]
    UnsupportedAction { driver: String, action: String },
    #[error("invalid peripheral command parameters: {0}")]
    InvalidParams(String),
    #[error("peripheral I/O error: {0}")]
    Io(String),
}

/// Asynchronous event emitted by a peripheral driver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeripheralEvent {
    pub driver: String,
    pub event: String,
    #[serde(default)]
    pub payload: Value,
}

/// Extension trait for non-printer station hardware (cash drawers, serial devices, scales, etc.).
pub trait PeripheralDriver: Send + Sync {
    /// Stable identifier matching `PeripheralCommand::driver`.
    fn driver_id(&self) -> &'static str;

    /// Capability keys advertised by this driver.
    fn capabilities(&self) -> Vec<String>;

    /// Executes a command addressed to this driver.
    ///
    /// # Errors
    /// Returns [`PeripheralError`] if the action or params are invalid or the hardware call fails.
    fn execute(&self, cmd: &PeripheralCommand) -> Result<Value, PeripheralError>;

    /// Drains any pending hardware events observed since the last poll.
    fn poll_events(&self) -> Vec<PeripheralEvent> {
        Vec::new()
    }
}

/// Thread-safe registry of active [`PeripheralDriver`] instances.
#[derive(Default, Clone)]
pub struct PeripheralRegistry {
    drivers: Arc<RwLock<BTreeMap<String, Arc<dyn PeripheralDriver>>>>,
}

impl PeripheralRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, driver: Arc<dyn PeripheralDriver>) {
        let mut guard = self
            .drivers
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.insert(driver.driver_id().to_string(), driver);
    }

    #[must_use]
    pub fn driver_ids(&self) -> Vec<String> {
        let guard = self
            .drivers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.keys().cloned().collect()
    }

    #[must_use]
    pub fn capabilities(&self) -> BTreeMap<String, Vec<String>> {
        let guard = self
            .drivers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .iter()
            .map(|(id, drv)| (id.clone(), drv.capabilities()))
            .collect()
    }

    /// Dispatches `cmd` to the matching registered driver.
    ///
    /// # Errors
    /// Returns [`PeripheralError::NotFound`] if no driver matches `cmd.driver`, or propagates
    /// the driver's own [`PeripheralError`].
    pub fn dispatch(&self, cmd: &PeripheralCommand) -> Result<Value, PeripheralError> {
        let driver = {
            let guard = self
                .drivers
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.get(&cmd.driver).cloned()
        };
        let Some(driver) = driver else {
            return Err(PeripheralError::NotFound(cmd.driver.clone()));
        };
        driver.execute(cmd)
    }

    /// Collects queued events from all registered drivers.
    #[must_use]
    pub fn poll_all_events(&self) -> Vec<PeripheralEvent> {
        let drivers: Vec<Arc<dyn PeripheralDriver>> = {
            let guard = self
                .drivers
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.values().cloned().collect()
        };
        let mut events = Vec::new();
        for drv in drivers {
            events.extend(drv.poll_events());
        }
        events
    }
}
