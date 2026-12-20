//! Long-running local tool requests share a bounded worker. Cancelling the
//! waiter drops its IPC request and keeps results from an old configuration
//! out of a new view.
use super::{
    api::Api,
    events::{Event, Page},
    process::CoreFiles,
};
use anyhow::Result;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub enum Tool {
    Probe {
        proxy: String,
        services: bool,
    },
    Provider {
        profile: String,
        request: super::providers::Request,
    },
}

impl Tool {
    pub(super) async fn run(self, api: Api, files: CoreFiles, current: String) -> Result<Event> {
        match self {
            Self::Provider { profile, request } => {
                anyhow::ensure!(profile == current, "订阅已切换，请重新选择集合");
                request.run(&api, files.dir, profile).await
            }
            Self::Probe { proxy, services } => {
                super::probe::selected(api.ipc()?, proxy, services).await
            }
        }
    }
}

pub(super) struct Job {
    pub ticket: Option<u64>,
    pub origin: Option<Page>,
    pub selection: Option<u64>,
    pub task: JoinHandle<Result<Event>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}
