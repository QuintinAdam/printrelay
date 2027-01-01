//! HTTP-only polling helper (always enabled, 45-second default interval).

use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::MissedTickBehavior;

/// Default interval between fallback `GET /api/hardware/v1/jobs/next` polls.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(45);

/// Emits periodic wakeups on `wake_tx` until `shutdown` fires.
#[derive(Debug, Clone, Copy)]
pub struct PollingLoop {
    interval: Duration,
}

impl Default for PollingLoop {
    fn default() -> Self {
        Self::new(DEFAULT_POLL_INTERVAL)
    }
}

impl PollingLoop {
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval: interval.max(Duration::from_secs(1)),
        }
    }

    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    pub async fn run(&self, wake_tx: mpsc::Sender<()>, mut shutdown: watch::Receiver<bool>) {
        let mut ticker = tokio::time::interval(self.interval);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        ticker.tick().await;
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if wake_tx.send(()).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
}
