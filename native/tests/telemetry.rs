//! Repeatable, offline telemetry workload. No Concord binary or network.
use anyhow::Result;
use clash_party_native::engine::{
    api::{Connections, Summary},
    usage::{Counters, Dimension, Range, Recorder},
};
use serde_json::json;
use std::time::Instant;

#[test]
#[ignore = "synthetic throughput sample, run with --release --test telemetry -- --ignored --nocapture"]
fn offline_snapshots() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let start = 1_800_000_000_000i64;
    let mut db = Recorder::open(&tmp.path().join("offline.db"), start)?;
    let mut compact_db = Recorder::open(&tmp.path().join("compact.db"), start)?;
    const COUNT: u64 = 5000;
    const ROUNDS: u64 = 30;
    let mut data=(0..COUNT).map(|n|json!({
        "id":format!("id-{n}"), "metadata":{"host":format!("n{}.example.invalid",n%250),"sourceIP":"127.0.0.1",
        "network":"tcp","destinationIP":"192.0.2.1","destinationPort":"443","process":"fixture","processPath":"/fixture"},
        "chains":["DIRECT"],"rule":"Match","start":"2020-01-01T00:00:00Z"
    })).collect::<Vec<_>>();
    let mut measured = [Vec::new(), Vec::new(), Vec::new()];
    let mut bytes = 0;
    for round in 0..=ROUNDS {
        for row in &mut data {
            row["download"] = json!(round * 1024);
            row["upload"] = json!(round * 256);
        }
        let encoded = serde_json::to_vec(&json!({"connections":data}))?;
        bytes = encoded.len();
        let now = start + round as i64 * 1000;
        for offset in 0..3 {
            let lane = (round as usize + offset) % 3;
            let before = Instant::now();
            let summary = match lane {
                0 => {
                    let snapshot: Connections = serde_json::from_slice(&encoded)?;
                    db.record(&snapshot, now)?;
                    Summary::from(&snapshot)
                }
                1 => {
                    let counters = Counters::decode(&encoded)?;
                    compact_db.record_counters(&counters, now)?;
                    counters.summary()
                }
                _ => Summary::decode(&encoded)?,
            };
            let elapsed = before.elapsed().as_micros();
            assert_eq!(summary.count, COUNT as usize);
            if round > 0 {
                measured[lane].push(elapsed);
            }
        }
    }
    let report = db.report(Range::Hour, Dimension::Host, start + ROUNDS as i64 * 1000)?;
    assert_eq!(report.upload, 256 * COUNT * ROUNDS);
    assert_eq!(report.download, 1024 * COUNT * ROUNDS);
    assert_eq!(report.rows.len(), 250);
    let compact = compact_db.report(Range::Hour, Dimension::Host, start + ROUNDS as i64 * 1000)?;
    assert_eq!(compact.rows, report.rows);
    assert_eq!(compact.points, report.points);
    println!("{COUNT} connections, {ROUNDS} samples, {bytes} bytes in last payload.");
    for (path, mut elapsed) in [
        "connections + recording",
        "overview/background + recording",
        "overview only",
    ]
    .into_iter()
    .zip(measured)
    {
        elapsed.sort_unstable();
        println!(
            "{path}: decode + optional aggregate and scheduled SQLite flush + drop, median {} us, p95 {} us",
            (elapsed[14] + elapsed[15]) / 2,
            elapsed[28]
        );
    }
    Ok(())
}
