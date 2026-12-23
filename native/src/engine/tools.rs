//! Long-running local tool requests share a bounded worker. Cancelling the
//! waiter drops its IPC request and keeps results from an old configuration
//! out of a new view.
use super::{
    api::Api,
    events::{Event, Page},
    process::CoreFiles,
};
use anyhow::{Context, Result};
use std::path::PathBuf;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub enum Tool {
    Mesh(super::mesh::Request),
    Mitm(super::mitm::Request),
    Rules(super::rules::Request),
    Probe {
        proxy: String,
        services: bool,
    },
    NodePlugin {
        plugin: super::plugins::NodePlugin,
        proxy: String,
    },
    Provider {
        profile: String,
        request: super::providers::Request,
    },
}

pub(super) struct Session {
    pub running: Option<(Api, CoreFiles)>,
    pub assets: PathBuf,
    pub current: String,
    pub local_scripts: serde_json::Value,
}
impl Session {
    pub fn live(&self) -> Result<&(Api, CoreFiles)> {
        self.running.as_ref().context("请先启动内核")
    }

    pub async fn isolated(&self) -> Result<super::process::Inspector> {
        super::process::Inspector::isolated(crate::config::core::binary(&self.assets)?).await
    }
}

impl Tool {
    pub(super) async fn run(self, session: Session) -> Result<Event> {
        match self {
            Self::Mesh(request) => request.run(session.live()?.0.ipc()?).await,
            Self::Mitm(request) => request.run(&session).await,
            Self::Rules(request) => request.run(&session).await,
            Self::Provider { profile, request } => {
                anyhow::ensure!(profile == session.current, "订阅已切换，请重新选择集合");
                let (api, files) = session.live()?;
                request.run(api, files.dir.clone(), profile).await
            }
            Self::Probe { proxy, services } => {
                super::probe::selected(session.live()?.0.ipc()?, proxy, services).await
            }
            Self::NodePlugin { plugin, proxy } => {
                let result =
                    super::plugins::node::run(session.live()?.0.ipc()?, &plugin, &proxy).await?;
                Ok(Event::NodePluginResult(std::sync::Arc::new(result)))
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
