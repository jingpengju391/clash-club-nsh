//! One connection subscription survives view changes while recording is enabled.
use super::{
    api::{Connection, Connections, Metadata, Summary},
    process::rpc::{Rpc, Subscription},
    usage::Recorder,
};
use crate::config::{array, now, string};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};
use tokio::time::{Instant, timeout};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Delta {
    #[serde(alias = "connections")]
    opened: Vec<Value>,
    counters: Vec<Counter>,
    closed: Vec<u64>,
    ended: Vec<Value>,
}
#[derive(Deserialize)]
struct Counter {
    id: u64,
    upload: u64,
    download: u64,
}

fn connection(v: &Value) -> Result<(u64, Connection)> {
    let id = v["id"].as_u64().context("连接编号缺失")?;
    let start =
        chrono::DateTime::from_timestamp_millis(v["start"].as_i64().context("连接时间缺失")?)
            .context("连接时间无效")?;
    let text = |k| string(v, k).to_owned();
    let port = |k: &str| v[k].as_u64().map(|n| n.to_string()).unwrap_or_default();
    Ok((
        id,
        Connection {
            id: id.to_string(),
            start: start.to_rfc3339(),
            upload: v["upload"].as_u64().unwrap_or_default(),
            download: v["download"].as_u64().unwrap_or_default(),
            rule: text("rule"),
            rule_payload: text("rulePayload"),
            chains: array(v, "chains")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            metadata: Metadata {
                network: text("network"),
                kind: text("inboundType"),
                source_ip: text("sourceIp"),
                source_port: port("sourcePort"),
                destination_ip: text("destinationIp"),
                destination_port: port("destinationPort"),
                host: text("host"),
                process: text("process"),
                process_path: text("processPath"),
            },
            diagnostics: super::diagnostics::connection(v),
        },
    ))
}

pub(super) struct Live {
    rpc: Rpc,
    feed: Option<Subscription>,
    rows: BTreeMap<u64, Connection>,
    pub routes: tokio::sync::watch::Sender<super::probe::Routes>,
    pub record: bool,
    pub dirty: bool,
    session: String,
    pub ledger: [u64; 2],
    pub last_end: String,
    pub interruptions: u64,
    pub audit_pending: bool,
    next_audit: Instant,
}

impl Live {
    pub async fn start(rpc: Rpc, mut db: Option<&mut Recorder>) -> Result<Self> {
        let mut live = Self {
            rpc,
            feed: None,
            rows: BTreeMap::new(),
            routes: tokio::sync::watch::Sender::default(),
            record: db.is_some(),
            dirty: true,
            session: uuid::Uuid::new_v4().to_string(),
            ledger: [0; 2],
            last_end: String::new(),
            interruptions: 0,
            audit_pending: false,
            next_audit: Instant::now() + Duration::from_secs(5),
        };
        let result = async {
            if let Some(db) = db.as_deref_mut() {
                db.detail = [0; 2];
                live.audit(db).await?;
            }
            live.resync(db).await
        }
        .await;
        if let Err(error) = result {
            let _ = live.stop_meter().await;
            return Err(error);
        }
        Ok(live)
    }

    pub async fn resync(&mut self, db: Option<&mut Recorder>) -> Result<()> {
        self.feed = None;
        let mut feed = timeout(
            Duration::from_secs(2),
            self.rpc
                .subscribe("connection.watch", json!({"counters":true,"maxBatchMs":30})),
        )
        .await??;
        self.apply(feed.snapshot.take(), db, true)?;
        self.feed = Some(feed);
        Ok(())
    }

    pub fn connected(&self) -> bool {
        self.feed.is_some()
    }

    pub fn open_count(&self) -> Option<usize> {
        self.connected().then_some(self.rows.len())
    }

    pub async fn next(&mut self) -> Result<Vec<Value>> {
        let Some(feed) = &mut self.feed else {
            // The service's persistent timer drives retries even if select cancels this future.
            return std::future::pending().await;
        };
        let result = feed.next().await;
        if result.is_err() {
            self.feed = None;
            self.interruptions += 1;
        }
        result
    }

    pub fn apply(&mut self, value: Value, db: Option<&mut Recorder>, full: bool) -> Result<()> {
        let delta: Delta = serde_json::from_value(value)?;
        if full {
            self.rows.clear();
        }
        let mut changed = HashSet::new();
        for opened in delta.opened {
            let (id, row) = connection(&opened)?;
            if let Some(reason) = opened["failure"]["kind"].as_str() {
                self.last_end = super::diagnostics::failure(id, reason);
            }
            if self.routes.receiver_count() > 0 {
                self.routes.send_if_modified(|routes| routes.observe(&row));
            }
            changed.insert(id);
            self.rows.insert(id, row);
        }
        for c in delta.counters {
            if let Some(row) = self.rows.get_mut(&c.id) {
                row.upload = c.upload;
                row.download = c.download;
                changed.insert(c.id);
            }
        }
        if let Some(db) = db.filter(|_| self.record) {
            db.changed(
                changed.iter().filter_map(|id| self.rows.get(id)),
                &delta.closed,
                now(),
                full,
            )?;
        }
        for end in delta.ended {
            if matches!(string(&end, "reason"), "timeout" | "reset" | "error") {
                self.last_end = super::diagnostics::failure(
                    end["id"].as_u64().unwrap_or_default(),
                    string(&end, "reason"),
                );
            }
        }
        for id in delta.closed {
            self.rows.remove(&id);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn snapshot(&mut self, s: Summary) -> Connections {
        self.dirty = false;
        Connections {
            connections: self.rows.values().cloned().collect(),
            memory: s.memory,
            upload_total: s.upload_total,
            download_total: s.download_total,
        }
    }

    pub fn has_ledger(&self) -> bool {
        self.record
            && ["usage.take", "usage.ack", "usage.stop"]
                .iter()
                .all(|m| self.rpc.supports(m))
    }
    async fn audit(&mut self, db: &mut Recorder) -> Result<bool> {
        if !self.has_ledger() {
            db.flush(now())?;
            return Ok(false);
        }
        let batch = self.rpc.call("usage.take", json!({})).await?;
        let id = batch["id"].as_u64().context("流量批次无效")?;
        if id == 0 {
            db.flush(now())?;
            return Ok(false);
        }
        let mut bytes = [0u64; 2];
        for row in array(&batch, "entries") {
            bytes[0] += row["up"].as_u64().context("上行流量无效")?;
            bytes[1] += row["down"].as_u64().context("下行流量无效")?;
        }
        if db.audit(&self.session, id, bytes, now())? {
            self.ledger[0] += bytes[0];
            self.ledger[1] += bytes[1];
        }
        self.rpc.call("usage.ack", json!({"id":id})).await?;
        Ok(true)
    }

    pub async fn check(&mut self, mut db: Option<&mut Recorder>) -> Result<()> {
        if !self.connected() {
            let _ = self.resync(db.as_deref_mut()).await;
        }
        if self.record
            && let Some(db) = db
            && Instant::now() >= self.next_audit
        {
            self.next_audit = Instant::now() + Duration::from_secs(5);
            // A delayed ledger or lost ack must not suspend source-IP accounting.
            self.audit_pending = !matches!(
                timeout(Duration::from_secs(2), self.audit(db)).await,
                Ok(Ok(_))
            );
            if self.audit_pending {
                db.flush(now())?;
            }
        }
        Ok(())
    }

    pub async fn finish(&mut self, db: &mut Recorder) -> Result<()> {
        if !self.record {
            return Ok(());
        }
        // Settle queued close events and sample still-open counters once.
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline
            && let Ok(Ok(rows)) = timeout(Duration::from_millis(65), self.next()).await
        {
            for row in rows {
                self.apply(row, Some(db), false)?;
            }
        }
        self.resync(Some(db)).await?;
        db.flush(now())?;
        if self.has_ledger() {
            for _ in 0..8 {
                if !self.audit(db).await? {
                    break;
                }
            }
        }
        Ok(())
    }

    pub async fn stop_meter(&self) -> Result<()> {
        if self.has_ledger() {
            timeout(
                Duration::from_millis(500),
                self.rpc.call("usage.stop", json!({})),
            )
            .await??;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::loopback::*;
    use crate::engine::usage::{Dimension, Range};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn partial_counters_keep_other_baselines_and_audit_replays_are_idempotent() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let t = now();
        let mut db = Recorder::open(&tmp.path().join("usage.db"), t)?;
        let row = |id, upload| connection(&json!({"id":id,"start":t,"upload":upload})).map(|r| r.1);
        db.changed([&row(1, 1)?, &row(2, 2)?].into_iter(), &[], t, true)?;
        db.changed([&row(1, 5)?].into_iter(), &[1], t, false)?;
        db.changed([&row(2, 6)?].into_iter(), &[], t, false)?;
        db.changed([&row(2, 6)?].into_iter(), &[], t, true)?;
        assert_eq!(db.detail, [11, 0]);
        assert!(db.audit("a", 1, [11, 0], t)?);
        assert!(!db.audit("a", 1, [11, 0], t)?);
        assert!(db.audit("b", 1, [11, 0], t)?);
        assert_eq!(db.report(Range::Hour, Dimension::Source, t)?.upload, 11);
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires prepared Concord sidecar"]
    async fn short_loopback_connections_match_ledger_and_traffic() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let (core, port) = start(tmp.path(), json!({"rules":["MATCH,DIRECT"]})).await?;
        let rpc = core.api.rpc.clone().unwrap();
        let mut db = Recorder::open(&tmp.path().join("usage.db"), now())?;
        let mut live = Live::start(rpc.clone(), Some(&mut db)).await?;
        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        timeout(Duration::from_secs(10), async {
            for _ in 0..50 {
                let (mut a, mut b) = pair(port, &target).await?;
                let mut buf = [0; 1024];
                a.write_all(&[1; 1024]).await?;
                b.read_exact(&mut buf).await?;
                b.write_all(&buf).await?;
                a.read_exact(&mut buf).await?;
            }
            while !live.rows.is_empty() || db.detail != [51200; 2] {
                for event in live.next().await? {
                    live.apply(event, Some(&mut db), false)?;
                }
            }
            anyhow::Ok(())
        })
        .await??;
        live.finish(&mut db).await?;
        live.stop_meter().await?;
        assert_eq!(db.detail, [51200; 2]);
        assert_eq!(live.ledger, db.detail);
        let report = db.report(Range::Hour, Dimension::Source, now())?;
        assert_eq!(report.rows, vec![("127.0.0.1".into(), 51200, 51200)]);
        let feed = rpc
            .subscribe("traffic.watch", json!({"intervalMs":1000}))
            .await?;
        assert_eq!(feed.snapshot["totalUp"], 51200);
        assert_eq!(feed.snapshot["totalDown"], 51200);
        assert_eq!(
            rpc.call("core.stats", json!({"view":"detail"})).await?["connections"]["open"],
            0
        );
        core.stop().await
    }
}
