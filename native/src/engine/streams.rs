use super::{
    api::{Api, Speed, Summary},
    events::{Event, Page},
};
use anyhow::Result;
use hyper::body::Bytes;
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinHandle, time::sleep};

pub enum Sample {
    Snapshot(u64, Bytes),
    Speed(u64, Speed),
    Totals(u64, Summary, serde_json::Value),
    Dns(u64, super::diagnostics::DnsBatch),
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
    native: bool,
    dns: bool,
}

impl Selection {
    fn for_view(page: Option<Page>, record: bool, tray: bool) -> Self {
        let interval = match page {
            Some(Page::Connections | Page::Overview | Page::Portrait) => Some(1000),
            _ if record => Some(2500),
            _ => None,
        };
        Self {
            interval,
            speed: page.is_some() || tray,
            native: false,
            dns: false,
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

    pub fn sync(
        &mut self,
        api: &Api,
        tx: &mpsc::Sender<Sample>,
        page: Option<Page>,
        record: bool,
        tray: bool,
        native: bool,
    ) {
        let mut selection = Selection::for_view(page, record, tray);
        selection.native = native;
        if native {
            selection.interval = page.map(|_| 1000);
            selection.dns = matches!(page, Some(Page::Dns | Page::Connections))
                && api.rpc.as_ref().is_some_and(|r| r.supports("dns.watch"));
        }
        if self.selection.as_ref() == Some(&selection) {
            return;
        }
        self.stop();
        let mut paths = vec![];
        if native {
            let generation = self.generation;
            if selection.dns {
                let tx = tx.clone();
                let rpc = api.rpc.clone().unwrap();
                self.tasks.push(tokio::spawn(async move {
                    while !tx.is_closed() {
                        let _ = dns(&rpc, &tx, generation).await;
                        sleep(Duration::from_secs(1)).await;
                    }
                }));
            }
            if selection.speed {
                let tx = tx.clone();
                let rpc = api.rpc.clone().unwrap();
                let stats = selection.interval.is_some();
                self.tasks.push(tokio::spawn(async move {
                    while !tx.is_closed() {
                        let _ = traffic(&rpc, &tx, generation, stats).await;
                        sleep(Duration::from_secs(1)).await;
                    }
                }));
            }
            self.selection = Some(selection);
            return;
        }
        if let Some(interval) = selection.interval {
            paths.push(format!("/connections?interval={interval}"))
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

async fn dns(
    rpc: &super::process::rpc::Rpc,
    tx: &mpsc::Sender<Sample>,
    generation: u64,
) -> Result<()> {
    let mut feed = rpc
        .subscribe("dns.watch", serde_json::json!({"maxBatchMs":100}))
        .await?;
    collect_dns(&mut feed, tx, generation).await
}

async fn collect_dns(
    feed: &mut super::process::rpc::Subscription,
    tx: &mpsc::Sender<Sample>,
    generation: u64,
) -> Result<()> {
    let mut publish = tokio::time::interval(Duration::from_millis(250));
    publish.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pending = super::diagnostics::DnsBatch::default();
    loop {
        tokio::select! {
            rows=feed.next()=>for row in rows? {pending.push(&row)},
            _=publish.tick()=>if !pending.is_empty() && let Ok(slot)=tx.try_reserve(){
                slot.send(Sample::Dns(generation,std::mem::take(&mut pending)));
            }
        }
    }
}

async fn traffic(
    rpc: &super::process::rpc::Rpc,
    tx: &mpsc::Sender<Sample>,
    generation: u64,
    stats: bool,
) -> Result<()> {
    use serde_json::json;
    let mut feed = rpc
        .subscribe("traffic.watch", json!({"intervalMs":1000}))
        .await?;
    let mut v = feed.snapshot.take();
    loop {
        tx.send(Sample::Speed(
            generation,
            Speed {
                up: v["up"].as_u64().unwrap_or_default(),
                down: v["down"].as_u64().unwrap_or_default(),
            },
        ))
        .await?;
        if stats {
            let detail = rpc.call("core.stats", json!({"view":"detail"})).await?;
            let summary = Summary {
                count: detail["connections"]["open"].as_u64().unwrap_or_default() as usize,
                memory: detail["rss"].as_u64().unwrap_or_default(),
                upload_total: v["totalUp"].as_u64().unwrap_or_default(),
                download_total: v["totalDown"].as_u64().unwrap_or_default(),
            };
            tx.send(Sample::Totals(generation, summary, detail)).await?;
        }
        v = feed
            .next()
            .await?
            .pop()
            .ok_or_else(|| anyhow::anyhow!("内核流量事件为空"))?;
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
        } else {
            Sample::Speed(generation, feed.read().await?)
        };
        *retry = 1;
        if tx.send(incoming).await.is_err() {
            return Ok(());
        }
    }
}

impl Sample {
    pub fn ui(self, generation: u64) -> Option<Event> {
        match self {
            Self::Dns(g, line) if g == generation => Some(Event::DnsActivity(line)),
            Self::Speed(g, v) if g == generation => Some(Event::Speed(v)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires prepared Concord sidecar"]
    async fn loopback_dns_collects_every_query_in_a_batch() -> Result<()> {
        use crate::{
            config::Catalog,
            engine::{
                events::DnsIndex,
                process::{CoreFiles, Process},
            },
            storage::{Workspace, assets},
        };
        use serde_json::json;
        use tokio::net::UdpSocket;
        let dir = tempfile::tempdir()?;
        let ws = Workspace::open(dir.path().into())?;
        let files = CoreFiles::locate(&ws, &assets()?, &Catalog::load(&ws)?)?;
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        let cfg = json!({"mixed-port":0,"allow-lan":false,"dns":{"enable":true,"listen":"","nameserver":[socket.local_addr()?.to_string()]},"tun":{"enable":false},"find-process-mode":"off","rules":["MATCH,DIRECT"]});
        files.write_config(&files.check(&cfg).await?)?;
        let core = Process::start(files).await?;
        let rpc = core.api.rpc.as_ref().unwrap();
        let mut feed = rpc
            .subscribe("dns.watch", json!({"maxBatchMs":100}))
            .await?;
        let responder = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                let (n, peer) = socket.recv_from(&mut buf).await.unwrap();
                buf[2] = 0x81;
                buf[3] = 0x83;
                socket.send_to(&buf[..n], peer).await.unwrap();
            }
        });
        let (tx, mut rx) = mpsc::channel(3);
        let collector = tokio::spawn(async move { collect_dns(&mut feed, &tx, 7).await });
        for n in 1..=12 {
            rpc.call(
                "dns.query",
                json!({"name":format!("private{n}.invalid"),"qtype":"A"}),
            )
            .await?;
        }
        let mut index = DnsIndex::default();
        let mut count = 0;
        tokio::time::timeout(Duration::from_secs(3), async {
            while count < 12 {
                let Some(Event::DnsActivity(batch)) = rx.recv().await.unwrap().ui(7) else {
                    panic!()
                };
                index.extend(batch);
                let mut detail = String::new();
                crate::engine::diagnostics::connection(
                    &json!({"dnsQueries":(1..=12).collect::<Vec<_>>()}),
                )
                .append(&mut detail, &index);
                count = detail.matches("查询详情").count();
                assert!(!detail.contains("private"));
            }
        })
        .await?;
        assert_eq!(index.recent().lines().count(), 5);
        responder.abort();
        collector.abort();
        core.stop().await
    }

    #[test]
    fn old_streams_cannot_update_the_new_view() {
        assert!(Sample::Dns(1, Default::default()).ui(2).is_none());
        assert!(Sample::Speed(1, Speed::default()).ui(2).is_none());
        assert!(Sample::Snapshot(1, Bytes::new()).ui(2).is_none());
    }
    #[test]
    fn no_hidden_window_telemetry_unless_requested() {
        let hidden = Selection::for_view(None, false, false);
        assert!(!hidden.speed && hidden.interval.is_none());
        assert_eq!(Selection::for_view(None, true, false).interval, Some(2500));
    }
}
