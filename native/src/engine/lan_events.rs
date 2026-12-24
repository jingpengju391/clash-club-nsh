//! Keep deadlines outside the select future: UI and core messages can cancel
//! that future on every iteration of the service event loop.
use std::time::Duration;
use tokio::time::{Instant, sleep_until};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::Source;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Source;

const SETTLE: Duration = Duration::from_millis(550);

#[derive(Default)]
pub(super) struct Events {
    #[cfg(any(target_os = "linux", windows))]
    source: Option<Source>,
    deadline: Option<Instant>,
}

impl Events {
    pub(super) fn new() -> Self {
        let mut events = Self::default();
        events.subscribe();
        // Cover an address change between compilation and listener registration.
        events.schedule(SETTLE);
        events
    }

    fn subscribe(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        if self.source.is_none() {
            self.source = Source::open().ok();
        }
    }

    pub(super) fn schedule(&mut self, delay: Duration) {
        self.deadline = Some(Instant::now() + delay);
    }

    async fn notification(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(source) = &mut self.source {
            if source.wait().await.is_err() {
                self.source = None;
            }
            return;
        }
        // macOS signals physical path changes via the existing path monitor.
        std::future::pending().await
    }

    pub(super) async fn next(&mut self) {
        loop {
            let deadline = self.deadline;
            tokio::select! {
                biased;
                _ = async { sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                    self.subscribe();
                    self.deadline = None;
                    // Linux also watches DNS files. Other platforms need a
                    // fallback for DNS-only changes, as do failed subscriptions.
                    #[cfg(target_os = "linux")]
                    if self.source.is_some() { return; }
                    self.schedule(Duration::from_secs(60));
                    return;
                }
                _ = self.notification() => self.schedule(SETTLE),
            }
        }
    }
}
