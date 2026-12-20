use super::{Api, Delay, Proxies, Proxy};
use crate::engine::process::rpc::{Rpc, Subscription};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};

#[derive(Debug, Deserialize)]
pub struct Selection {
    pub changed: bool,
    pub seq: u64,
}

#[derive(Deserialize)]
struct Changes {
    #[serde(default)]
    groups: Vec<Value>,
    #[serde(default)]
    nodes: Vec<Value>,
    #[serde(default)]
    removed: Vec<String>,
}

#[derive(Deserialize)]
struct States {
    proxies: Vec<State>,
}
#[derive(Deserialize)]
struct State {
    name: String,
    udp: bool,
    alive: bool,
    history: Vec<Delay>,
}

impl Proxies {
    fn merge(&mut self, value: Value, mut changed: Option<&mut Vec<String>>) -> Result<()> {
        let delta: Changes = serde_json::from_value(value)?;
        for key in delta.removed {
            self.proxies.remove(&key);
        }
        for mut item in delta.nodes.into_iter().chain(delta.groups) {
            let Value::String(name) = item["name"].take() else {
                anyhow::bail!("缺少代理名称")
            };
            if let Some(names) = changed.as_mut() {
                names.push(name.clone());
            }
            self.proxies
                .insert(name, serde_json::from_value::<Proxy>(item)?);
        }
        Ok(())
    }

    async fn route_states(&mut self, rpc: &Rpc, mode: &str) -> Result<()> {
        if let Some((_, names)) = self.route_choices(mode)
            && !names.is_empty()
        {
            let params = json!({"names":names});
            self.states(rpc, params).await?;
        }
        Ok(())
    }

    async fn states(&mut self, rpc: &Rpc, params: Value) -> Result<()> {
        let states: States = serde_json::from_value(rpc.call("proxy.states", params).await?)?;
        for state in states.proxies {
            if let Some(p) = self.proxies.get_mut(&state.name) {
                p.udp = state.udp;
                p.alive = Some(state.alive);
                p.history = state.history;
            }
        }
        Ok(())
    }
}

pub(crate) enum Update {
    Topology(Vec<Value>),
    Events(Vec<Value>),
}

pub(crate) struct ProxyWatch {
    rpc: Rpc,
    route_mode: Option<String>,
    feed: Subscription,
    delays: Option<Subscription>,
    awaiting: HashMap<String, (String, Instant)>,
    pub current: Arc<Proxies>,
}

impl ProxyWatch {
    pub async fn open(rpc: &Rpc, route_mode: Option<&str>) -> Result<Self> {
        let delays = if rpc.supports("events.watch") {
            rpc.subscribe("events.watch", json!({"delays":true,"maxBatchMs":200}))
                .await
                .ok()
        } else {
            None
        };
        let mut feed = rpc.subscribe("proxy.watch", json!({})).await?;
        let mut current = Proxies::default();
        current.merge(feed.snapshot.take(), None)?;
        if let Some(mode) = route_mode {
            current.route_states(rpc, mode).await?;
        } else {
            current.states(rpc, json!({})).await?;
        }
        Ok(Self {
            rpc: rpc.clone(),
            route_mode: route_mode.map(str::to_owned),
            feed,
            delays,
            awaiting: HashMap::new(),
            current: Arc::new(current),
        })
    }

    // A successful select acknowledges the intent immediately. An unchanged
    // route may never produce a proxy delta, even when a pin was added/removed.
    pub fn selected(&mut self, group: &str, target: &str, changed: bool) -> bool {
        let Some(item) = self.current.proxies.get(group) else {
            return false;
        };
        if !target.is_empty() && !item.all.iter().any(|m| m == target) {
            return false;
        }
        if changed || self.awaiting.contains_key(group) {
            self.awaiting.insert(
                group.to_owned(),
                (target.to_owned(), Instant::now() + Duration::from_secs(2)),
            );
        }
        if (!target.is_empty() && item.now != target)
            || item.fixed.as_ref().is_some_and(|v| v != target)
        {
            let item = Arc::make_mut(&mut self.current)
                .proxies
                .get_mut(group)
                .unwrap();
            if let Some(fixed) = &mut item.fixed {
                target.clone_into(fixed);
            }
            if !target.is_empty() {
                target.clone_into(&mut item.now);
            }
        }
        true
    }

    pub async fn next(&mut self) -> Result<Update> {
        let deadline = self.awaiting.values().map(|(_, deadline)| *deadline).min();
        let receive = async {
            tokio::select! {
                rows=self.feed.next()=>rows.map(Update::Topology),
                rows=async{self.delays.as_mut().unwrap().next().await},if self.delays.is_some()=>rows.map(Update::Events)
            }
        };
        match deadline {
            None => receive.await,
            Some(deadline) => timeout_at(deadline, receive)
                .await
                .map_err(|_| anyhow::anyhow!("等待代理组变更超时"))?,
        }
    }

    // delay.value is the just-recorded global sample. Never keep the URL
    // or clone the entire topology for a latency-only update.
    fn delays(&self, rows: Vec<Value>) -> HashMap<String, u32> {
        let visible = self.route_mode.as_ref().map(|mode| {
            self.current
                .route_choices(mode)
                .map(|(_, choices)| choices)
                .unwrap_or_default()
        });
        let mut changes = HashMap::new();
        for mut row in rows {
            if row["type"] != "delay" {
                continue;
            }
            if let (Some(value), Value::String(name)) = (row["value"].as_i64(), row["name"].take())
                && self.current.proxies.contains_key(&name)
                && visible
                    .as_ref()
                    .is_none_or(|choices| choices.contains(&&name))
            {
                changes.insert(name, u32::try_from(value).unwrap_or_default());
            }
        }
        changes
    }

    #[cfg(test)]
    pub(crate) fn subscription_id(&self) -> u64 {
        self.feed.id()
    }

    pub async fn apply(&mut self, rows: Result<Update>) -> Result<Option<HashMap<String, u32>>> {
        let rows = match rows? {
            Update::Topology(rows) => rows,
            Update::Events(rows) => return Ok(Some(self.delays(rows))),
        };
        let current = Arc::make_mut(&mut self.current);
        let mut changed = Vec::new();
        for row in rows {
            current.merge(row, Some(&mut changed))?;
        }
        for group in &changed {
            if let Some((expected, _)) = self.awaiting.get(group)
                && current
                    .proxies
                    .get(group)
                    .is_some_and(|p| p.fixed.as_deref().unwrap_or(&p.now) == expected)
            {
                self.awaiting.remove(group);
            }
        }
        if let Some(mode) = &self.route_mode {
            current.route_states(&self.rpc, mode).await?;
        } else if !changed.is_empty() {
            current.states(&self.rpc, json!({"names":changed})).await?;
        }
        Ok(None)
    }
}

impl Api {
    pub(crate) async fn load_states(&self, groups: &mut Proxies, names: &[String]) -> Result<()> {
        if !names.is_empty() {
            groups.states(self.ipc()?, json!({"names":names})).await?;
        }
        Ok(())
    }

    pub(crate) async fn topology(&self) -> Result<Proxies> {
        let mut groups = Proxies::default();
        groups.merge(self.ipc()?.call("proxy.groups", json!({})).await?, None)?;
        Ok(groups)
    }

    pub(crate) async fn routes(&self, mode: &str) -> Result<Option<super::RouteGroup>> {
        let mut groups = self.topology().await?;
        groups.route_states(self.ipc()?, mode).await?;
        Ok(groups.routes(mode))
    }

    pub async fn proxies(&self) -> Result<Proxies> {
        let mut groups = self.topology().await?;
        groups.states(self.ipc()?, json!({})).await?;
        Ok(groups)
    }

    pub async fn select(&self, group: &str, name: &str) -> Result<Selection> {
        Ok(serde_json::from_value(
            self.ipc()?
                .call("proxy.select", json!({"group":group,"proxy":name}))
                .await?,
        )?)
    }

    pub async fn unfix(&self, group: &str) -> Result<Selection> {
        self.select(group, "").await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::loopback::start;
    #[tokio::test]
    #[ignore = "requires bundled Concord"]
    async fn loopback_fixing_current_choice_changes_intent_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (core, _) = start(dir.path(), json!({"proxy-groups":[
            {"name":"Smart","type":"smart","proxies":["DIRECT","REJECT"],"url":"http://127.0.0.1:1","interval":0},
            {"name":"Auto","type":"url-test","proxies":["DIRECT","REJECT"],"url":"http://127.0.0.1:1","interval":0}
        ],"rules":["MATCH,DIRECT"]})).await?;
        let api = &core.api;
        for group in ["Smart", "Auto"] {
            let now = api.topology().await?.proxies[group].now.clone();
            let fixed = api.select(group, &now).await?;
            assert!(!fixed.changed);
            assert_eq!(api.select(group, &now).await?.seq, fixed.seq);
            assert_eq!(
                api.topology().await?.proxies[group].fixed.as_ref(),
                Some(&now)
            );
            let reset = api.unfix(group).await?;
            assert!(!reset.changed);
            assert!(reset.seq > fixed.seq);
            assert_eq!(api.unfix(group).await?.seq, reset.seq);
            assert_eq!(
                api.topology().await?.proxies[group].fixed.as_deref(),
                Some("")
            );
        }
        core.stop().await
    }

    #[tokio::test]
    #[ignore = "requires bundled Concord"]
    async fn loopback_proxy_health_updates_latency_without_reloading_groups() -> Result<()> {
        use crate::engine::process::Signal;
        let dir = tempfile::tempdir()?;
        let work = dir.path().join("work");
        std::fs::create_dir(&work)?;
        std::fs::write(
            work.join("nodes.yaml"),
            "proxies: [{name: local, type: http, server: 127.0.0.1, port: 1}]",
        )?;
        let (mut core,_)=start(dir.path(),json!({
            "proxy-providers":{"test":{"type":"file","path":"./nodes.yaml","health-check":{"enable":false,"url":"http://127.0.0.1:1"}}},
            "proxy-groups":[{"name":"A","type":"select","proxies":["DIRECT","REJECT"],"use":["test"]}],
            "rules":["MATCH,DIRECT"]
        })).await?;
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Signal::Events(changes) = core.next_signal().await
                    && !changes.providers.is_empty()
                {
                    break;
                }
            }
        })
        .await?;
        let rpc = core.api.ipc()?;
        let mut watch = ProxyWatch::open(rpc, None).await?;
        let first = watch.current.clone();
        let id = watch.subscription_id();
        rpc.call("provider.healthCheck", json!({"name":"test"}))
            .await?;
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let batch = watch.next().await;
                if let Some(changes) = watch.apply(batch).await?
                    && changes.get("local") == Some(&0)
                {
                    break;
                }
            }
            anyhow::Ok(())
        })
        .await??;
        assert_eq!(watch.subscription_id(), id);
        assert!(Arc::ptr_eq(&watch.current, &first));
        let synthetic = vec![
            json!({"type":"delay","name":"DIRECT","value":42}),
            json!({"type":"delay","name":"DIRECT","value":28}),
            json!({"type":"delay","name":"missing","value":24}),
            json!({"type":"stateChanged"}),
        ];
        assert_eq!(
            watch.delays(synthetic),
            HashMap::from([("DIRECT".into(), 28)])
        );
        let direct = ProxyWatch::open(rpc, Some("direct")).await?;
        assert!(
            direct
                .delays(vec![json!({"type":"delay","name":"DIRECT","value":6})])
                .is_empty()
        );
        core.stop().await
    }

    #[tokio::test]
    #[ignore = "requires bundled Concord"]
    async fn loopback_proxy_delta_selection_and_reset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (core,_)=start(dir.path(),json!({"proxy-groups":[
            {"name":"A","type":"select","proxies":["DIRECT","REJECT"],"icon":"icon"},
            {"name":"Auto","type":"url-test","proxies":["DIRECT","REJECT"],"url":"http://127.0.0.1:1","hidden":true}
        ],"rules":["MATCH,DIRECT"]})).await?;
        let api = &core.api;
        let rpc = api.rpc.as_ref().unwrap();
        let mut page = api.topology().await?;
        api.load_states(&mut page, &["DIRECT".into()]).await?;
        assert!(page.proxies["DIRECT"].alive.is_some());
        assert!(page.proxies["REJECT"].alive.is_none());
        let mut watch = ProxyWatch::open(rpc, None).await?;
        let reference: Proxies = api.get("/proxies").await?;
        let dashboard = ProxyWatch::open(rpc, Some("rule")).await?;
        assert_eq!(dashboard.current.routes("rule"), reference.routes("rule"));
        assert!(dashboard.current.proxies["DIRECT"].alive.is_some());
        assert!(dashboard.current.proxies["Auto"].alive.is_none());
        drop(dashboard);
        assert_eq!(watch.current.groups(), reference.groups());
        assert_eq!(
            watch.current.visible_groups(true),
            reference.visible_groups(true)
        );
        for (key, old) in &reference.proxies {
            let new = &watch.current.proxies[key];
            assert_eq!(
                (
                    &new.kind, &new.now, &new.all, &new.fixed, new.udp, new.hidden, &new.icon
                ),
                (
                    &old.kind, &old.now, &old.all, &old.fixed, old.udp, old.hidden, &old.icon
                )
            );
        }
        api.select("A", "REJECT").await?;
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while watch.current.proxies["A"].now != "REJECT" {
                let rows = watch.next().await;
                watch.apply(rows).await?;
            }
            anyhow::Ok(())
        })
        .await??;
        assert_eq!(
            watch.current.proxies["DIRECT"].alive,
            reference.proxies["DIRECT"].alive
        );
        api.select("Auto", "REJECT").await?;
        assert_eq!(
            api.proxies().await?.proxies["Auto"].fixed.as_deref(),
            Some("REJECT")
        );
        api.unfix("Auto").await?;
        assert_eq!(
            api.proxies().await?.proxies["Auto"].fixed.as_deref(),
            Some("")
        );
        drop(watch);
        core.stop().await
    }
}
