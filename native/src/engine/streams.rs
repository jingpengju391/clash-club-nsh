use super::{
    api::{Api, Speed},
    events::{Event, Log, Page},
};
use crate::config::string;
use anyhow::Result;
use hyper::body::Bytes;
use serde_json::Value;
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinHandle, time::sleep};

pub enum Sample {
    Snapshot(u64, Bytes),
    Log(u64, Log),
    Speed(u64, Speed),
}

#[derive(Default)]
pub struct Streams {
    pub generation: u64,
    tasks: Vec<JoinHandle<()>>,
    selection: Option<Selection>,
}

#[derive(Clone, PartialEq, Eq)]
struct Selection {
    interval: Option<u64>,
    speed: bool,
    logs: Option<String>,
}

impl Selection {
    fn for_view(page: Option<Page>, record: bool, tray: bool, level: &str) -> Self {
        let interval = match page {
            Some(Page::Connections | Page::Overview) => Some(1000),
            _ if record => Some(2500),
            _ => None,
        };
        let logs = (page == Some(Page::Logs)).then(|| match level {
            "debug" | "warning" | "error" => level.to_owned(),
            _ => "info".into(),
        });
        Self {
            interval,
            speed: page.is_some() || tray,
            logs,
        }
    }
}

impl Streams {
    pub fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for task in self.tasks.drain(..) {
            task.abort()
        }
        self.selection = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        api: &Api,
        tx: &mpsc::Sender<Sample>,
        page: Option<Page>,
        record: bool,
        tray: bool,
        level: &str,
    ) {
        let selection = Selection::for_view(page, record, tray, level);
        if self.selection.as_ref() == Some(&selection) {
            return;
        }
        self.stop();
        let mut paths = vec![];
        if let Some(interval) = selection.interval {
            paths.push(format!("/connections?interval={interval}"))
        }
        if let Some(level) = &selection.logs {
            paths.push(format!("/logs?level={level}"))
        }
        if selection.speed {
            paths.push("/traffic".into())
        }
        self.selection = Some(selection);
        for path in paths {
            let tx = tx.clone();
            let api = api.clone();
            let generation = self.generation;
            self.tasks.push(tokio::spawn(async move {
                let mut retry = 1;
                loop {
                    if tx.is_closed() {
                        break;
                    }
                    let _ = listen(&api, &tx, generation, &path, &mut retry).await;
                    sleep(Duration::from_secs(retry)).await;
                    retry = (retry * 2).min(15);
                }
            }));
        }
    }
}

impl Drop for Streams {
    fn drop(&mut self) {
        self.stop()
    }
}

async fn listen(
    api: &Api,
    tx: &mpsc::Sender<Sample>,
    generation: u64,
    path: &str,
    retry: &mut u64,
) -> Result<()> {
    let mut feed = api.stream(path).await?;
    loop {
        let incoming = if path.starts_with("/connections") {
            Sample::Snapshot(generation, feed.frame().await?)
        } else if path.starts_with("/logs") {
            let entry: Value = feed.read().await?;
            Sample::Log(
                generation,
                Log {
                    time: chrono::Local::now().format("%H:%M:%S").to_string(),
                    level: string(&entry, "type").to_owned(),
                    text: string(&entry, "payload").chars().take(2048).collect(),
                },
            )
        } else {
            Sample::Speed(generation, feed.read().await?)
        };
        *retry = 1;
        if matches!(incoming, Sample::Log(..)) {
            let _ = tx.try_send(incoming);
        } else if tx.send(incoming).await.is_err() {
            return Ok(());
        }
    }
}

impl Sample {
    pub fn ui(self, page: Option<Page>, generation: u64) -> Option<Event> {
        match self {
            Self::Speed(g, v) if g == generation => Some(Event::Speed(v)),
            Self::Log(g, v) if g == generation && page == Some(Page::Logs) => Some(Event::Log(v)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_streams_cannot_update_the_new_view() {
        assert!(
            Sample::Speed(1, Speed::default())
                .ui(Some(Page::Overview), 2)
                .is_none()
        );
        assert!(
            Sample::Snapshot(1, Bytes::new())
                .ui(Some(Page::Connections), 2)
                .is_none()
        );
    }
    #[test]
    fn no_hidden_window_streams_unless_requested() {
        let hidden = Selection::for_view(None, false, false, "debug");
        assert!(!hidden.speed && hidden.logs.is_none() && hidden.interval.is_none());
        assert_eq!(
            Selection::for_view(None, true, false, "info").interval,
            Some(2500)
        );
        assert!(
            Selection::for_view(Some(Page::Logs), false, false, "info")
                .logs
                .is_some()
        );
    }
}
