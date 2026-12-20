use super::*;
use crate::engine::events::ProfileNode;

// Never apply an unselected profile's listeners, rules, DNS or background downloads.
fn candidate(mut profile: Value) -> Result<(Value, Vec<ProfileNode>, bool)> {
    let mut partial = false;
    let mut config = json!({"proxies":[], "proxy-providers":{}, "rules":["MATCH,REJECT"]});
    if profile["proxies"].is_array() {
        config["proxies"] = profile["proxies"].take();
    }
    if let Some(sources) = profile["proxy-providers"].as_object_mut() {
        for (id, provider) in sources {
            if provider["type"] != "inline"
                || !provider["override"]["proxy-name"].is_null()
                || !provider["exclude-type"].is_null()
            {
                partial = true;
                continue;
            }
            let mut source = json!({"type":"inline"});
            for key in ["payload", "filter", "exclude-filter", "override"] {
                if !provider[key].is_null() {
                    source[key] = provider[key].take();
                }
            }
            config["proxy-providers"][id] = source;
        }
    }
    let group = uuid::Uuid::new_v4().to_string();
    config["proxy-groups"] = json!([{"name":group,"type":"select","include-all":true}]);
    let model = Proxies::preview(&config)?;
    let nodes = model.proxies[&group]
        .all
        .iter()
        .map(|name| {
            let p = &model.proxies[name];
            ProfileNode {
                name: name.clone(),
                kind: p.kind.clone(),
                udp: p.udp,
            }
        })
        .collect();
    Ok((config, nodes, partial))
}

impl Service {
    pub(super) fn cancel_preview(&mut self) {
        if let Some(task) = self.preview_job.take() {
            task.abort();
        }
    }

    pub(super) async fn profile_nodes(&mut self, serial: u64, id: String, names: Vec<String>) {
        self.cancel_preview();
        let Ok((config, nodes, partial)) = self
            .catalog
            .draft()
            .profile(&self.ws, &id)
            .and_then(candidate)
        else {
            self.emit(Event::ProfileDone(
                serial,
                Some("无法解析订阅，请检查本地内容或更新订阅".into()),
            ))
            .await;
            return;
        };
        if names.is_empty() {
            self.emit(Event::ProfileNodes(serial, nodes, partial)).await;
            return;
        }
        let tx = self.events.clone();
        let assets = self.assets.clone();
        let (url, ms) = self.delay_settings();
        self.preview_job = Some(tokio::spawn(async move {
            let result = async {
                let available: HashSet<_> = nodes.iter().map(|n| &n.name).collect();
                ensure!(names.iter().all(|n| available.contains(n)), "节点已变更");
                let inspector = Inspector::isolated(core::binary(&assets)?).await?;
                storage::atomic_write(
                    &inspector.dir.join("config.yaml"),
                    &serde_json::to_vec(&config)?,
                )?;
                inspector.rpc.call("config.apply", json!({})).await?;
                let mut pending = names.iter().cloned().collect();
                run_delays(
                    &inspector.rpc,
                    &names,
                    &url,
                    ms,
                    &mut pending,
                    &tx,
                    |name, ms| Event::ProfileDelay(serial, name, ms),
                )
                .await?;
                ensure!(pending.is_empty(), "未完成测速");
                anyhow::Ok(())
            }
            .await;
            let error = result
                .err()
                .map(|_| "测速未完成，请检查节点配置和内核状态".into());
            let _ = tx.send(Event::ProfileDone(serial, error)).await;
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_omits_listeners_downloads_and_health_checks() -> Result<()> {
        let (config, nodes, partial) = candidate(json!({
            "mixed-port":7890,"tun":{"enable":true},"dns":{"enable":true},
            "proxy-providers":{
                "network":{"type":"http","url":"https://example.invalid"},
                "local":{"type":"inline","filter":"^one","override":{"additional-prefix":"local-"},
                    "health-check":{"enable":true},"payload":[{"name":"one","type":"ss","udp":true},{"name":"two","type":"http"}]}
            }
        }))?;
        assert!(partial);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "local-one");
        assert!(nodes[0].udp);
        for key in ["mixed-port", "tun", "dns"] {
            assert!(config.get(key).is_none());
        }
        assert!(config["proxy-providers"]["network"].is_null());
        assert!(config["proxy-providers"]["local"]["health-check"].is_null());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires prepared Concord sidecar"]
    async fn loopback_inactive_profile_delay() -> Result<()> {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let tmp = tempfile::tempdir()?;
        let ws = Workspace::open(tmp.path().to_owned())?;
        let (tx, mut rx) = mpsc::channel(8);
        let mut s = Service::new(ws, storage::assets()?, tx, watch::channel(None).1)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut draft = s.catalog.draft();
        let first = draft.add(
            Kind::Profile,
            json!({"name":"active"}),
            "rules: ['MATCH,DIRECT']".into(),
        )?;
        let node = json!({"name":"sample","type":"http","server":"127.0.0.1","port":listener.local_addr()?.port()});
        let second=draft.add(Kind::Profile,json!({"name":"inactive"}),json!({
            "proxies":[node],"proxy-providers":{"inline":{"type":"inline","payload":[node],"override":{"additional-prefix":"other-"}}}
        }).to_string())?;
        s.ws.stage(&draft.changes)?.commit()?;
        s.catalog = draft.catalog;
        s.catalog.app["delayTestUrl"] = json!("http://127.0.0.1:1/probe");
        s.handle(Action::ProfileNodes(1, second.clone(), vec![]))
            .await?;
        let Some(Event::ProfileNodes(1, nodes, false)) = rx.recv().await else {
            anyhow::bail!("missing nodes")
        };
        assert_eq!(nodes.len(), 2);
        let serve = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut conn, _) = listener.accept().await?;
                let mut buf = [0; 1024];
                let len = conn.read(&mut buf).await?;
                assert!(buf[..len].starts_with(b"CONNECT 127.0.0.1:1 "));
                conn.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .await?;
                let len = conn.read(&mut buf).await?;
                assert!(String::from_utf8_lossy(&buf[..len]).contains("/probe"));
                tokio::time::sleep(Duration::from_millis(15)).await;
                conn.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await?;
            }
            anyhow::Ok(())
        });
        s.handle(Action::ProfileNodes(
            2,
            second,
            nodes.into_iter().map(|n| n.name).collect(),
        ))
        .await?;
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut seen = HashSet::new();
            loop {
                match rx.recv().await {
                    Some(Event::ProfileDelay(2, name, ms)) => {
                        assert!(ms > 0, "{name} failed");
                        seen.insert(name);
                    }
                    Some(Event::ProfileDone(2, None)) => break,
                    _ => anyhow::bail!("unexpected preview response"),
                }
            }
            assert_eq!(seen.len(), 2);
            serve.await??;
            anyhow::Ok(())
        })
        .await??;
        assert_eq!(s.catalog.current(), first);
        assert!(s.process.is_none());
        Ok(())
    }
}
