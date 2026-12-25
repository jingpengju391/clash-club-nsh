use super::{EXIT_BACKUPS, Report, Risk, Target, parse_exit_response, selected::check_stamp};
use crate::{
    config::{string, subscription::read_body},
    engine::{api::Proxies, events::Event, process::rpc::Rpc},
};
use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, stream};
use reqwest::{Client, Url, header::HeaderValue};
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};
use tokio::sync::mpsc;

const ESTIMATE: &str = "ipapi.is · 本地估算";

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub endpoint: String,
    pub key: String,
}

impl Source {
    pub fn validate(&self) -> Result<()> {
        if self.endpoint.is_empty() {
            ensure!(self.key.is_empty(), "请先填写自定义接口地址");
            return Ok(());
        }
        let url = Url::parse(&self.endpoint).context("请输入完整的 HTTPS 接口地址")?;
        ensure!(
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && self.endpoint.matches("{ip}").count() == 1
                && !url[..url::Position::BeforePath].contains("{ip}")
                && (url.path().contains("%7Bip%7D")
                    || url.query().is_some_and(|query| query.contains("{ip}"))),
            "请在 HTTPS 接口路径或查询参数中包含一个 IP 占位符（{}）",
            "{ip}"
        );
        ensure!(HeaderValue::from_str(&self.key).is_ok(), "API Key 格式无效");
        Ok(())
    }

    async fn lookup(&self, client: &Client, ip: IpAddr) -> Result<Value> {
        let url = self.endpoint.replace("{ip}", &ip.to_string());
        let mut request = client.get(url).header("Accept", "application/json");
        if !self.key.is_empty() {
            let mut key = HeaderValue::from_str(&self.key)?;
            key.set_sensitive(true);
            request = request.header("Key", key);
        }
        let response = request.send().await?.error_for_status()?;
        Ok(serde_json::from_slice(&read_body(response, 65536).await?)?)
    }
}

pub enum Update {
    Started(Vec<String>),
    Measured(String, Result<Box<Measurement>, String>),
    Done,
    Reset,
}

#[derive(Clone, Debug)]
pub struct Measurement {
    pub score: Option<u8>,
    pub source: &'static str,
    pub exit: Report,
    pub operator: Option<String>,
    pub vpn: Option<bool>,
    pub proxy: Option<bool>,
    pub tor: Option<bool>,
    pub abuse: Option<bool>,
    pub listed: Option<bool>,
    pub reports: Option<u64>,
    pub warning: Option<&'static str>,
}

pub fn eligible(model: &Proxies, name: &str) -> bool {
    let Some(node) = model.proxies.get(name) else {
        return false;
    };
    !name.trim().is_empty()
        && !matches!(
            name,
            "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE" | "GLOBAL"
        )
        && node.all.is_empty()
        && !node.pending_members
        && !matches!(
            node.kind.to_ascii_lowercase().as_str(),
            "" | "direct"
                | "reject"
                | "rejectdrop"
                | "reject-drop"
                | "pass"
                | "compatible"
                | "selector"
                | "smart"
                | "urltest"
                | "fallback"
                | "loadbalance"
                | "relay"
        )
}

fn operator(data: &Value) -> Option<String> {
    [
        &data["asOrganization"],
        &data["isp"],
        &data["asn"]["org"],
        &data["company"]["name"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|text| !text.is_empty() && text.len() <= 160 && !text.contains(char::is_control))
    .map(str::to_owned)
}

impl Measurement {
    pub fn estimated(&self) -> bool {
        self.source == ESTIMATE
    }

    pub(crate) fn from_exit(exit: Report, data: &Value) -> Self {
        let (score, source) = match exit.risk {
            Some(Risk::IpPure(value)) => (Some(100 - value), "IPPure"),
            Some(Risk::Estimated(value)) => (Some(100 - value), ESTIMATE),
            None => (None, "未提供风险分"),
        };
        Self {
            score,
            source,
            exit,
            operator: operator(data),
            vpn: data["is_vpn"].as_bool(),
            proxy: data["is_proxy"].as_bool(),
            tor: data["is_tor"].as_bool(),
            abuse: data["is_abuser"].as_bool(),
            listed: data["is_blacklisted"].as_bool(),
            reports: None,
            warning: None,
        }
    }

    fn supplement(&mut self, other: Self) {
        if other.exit.ip != self.exit.ip {
            self.warning = Some("两次探测出口不同，已忽略其他 IP 的信息");
            return;
        }
        if self.score.is_none() {
            self.score = other.score;
            self.source = other.source;
        }
        self.operator = self.operator.take().or(other.operator);
        self.exit.network = other.exit.network.or(self.exit.network);
        self.exit.country = self.exit.country.take().or(other.exit.country);
        self.exit.region = self.exit.region.take().or(other.exit.region);
        self.exit.city = self.exit.city.take().or(other.exit.city);
        self.vpn = other.vpn.or(self.vpn);
        self.proxy = other.proxy.or(self.proxy);
        self.tor = other.tor.or(self.tor);
        self.abuse = other.abuse.or(self.abuse);
        self.listed = other.listed.or(self.listed);
    }

    fn apply_custom(&mut self, response: &Value) -> Result<()> {
        let data = response.get("data").unwrap_or(response);
        let ip = data
            .get("ipAddress")
            .unwrap_or(&data["ip"])
            .as_str()
            .and_then(|value| value.parse::<IpAddr>().ok())
            .map(|addr| addr.to_canonical());
        ensure!(
            ip.is_some() && self.exit.ip == ip,
            "自定义接口返回的 IP 不匹配"
        );
        let score = data
            .get("abuseConfidenceScore")
            .unwrap_or(&data["fraudScore"])
            .as_u64()
            .filter(|&value| value <= 100)
            .context("无有效风险分")?;
        self.source = if data.get("abuseConfidenceScore").is_some() {
            "自定义接口 · 举报置信度"
        } else {
            "自定义接口 · 风险分"
        };
        self.score = Some(100 - score as u8);
        self.operator = operator(data).or(self.operator.take());
        self.tor = data["isTor"].as_bool().or(self.tor);
        self.proxy = data["isProxy"].as_bool().or(self.proxy);
        self.vpn = data["isVpn"].as_bool().or(self.vpn);
        self.listed = data["isBlacklisted"].as_bool().or(self.listed);
        self.reports = data["totalReports"].as_u64();
        Ok(())
    }
}

async fn observe(rpc: &Rpc, stamp: &Value, name: &str, url: &str) -> Result<Measurement> {
    let reply = rpc
        .call(
            "probe.outboundIp",
            json!({"proxy":name,"urls":[url],"timeout":5500}),
        )
        .await
        .map_err(|_| anyhow::anyhow!("内核探测失败"))?;
    check_stamp(&reply, stamp)?;
    ensure!(reply["error"].is_null(), "节点无法连接检测服务");
    let body = string(&reply, "body");
    ensure!(body.len() <= 65536, "检测响应过大");
    let exit = parse_exit_response(url, body).context("检测服务未返回有效出口 IP")?;
    let data: Value = serde_json::from_str(body).context("检测响应无效")?;
    Ok(Measurement::from_exit(exit, &data))
}

async fn measure(
    rpc: &Rpc,
    stamp: &Value,
    name: &str,
    custom: Option<(&Source, &Client)>,
) -> Result<Measurement> {
    let primary = observe(rpc, stamp, name, Target::Exit.url()).await;
    let extra = observe(rpc, stamp, name, EXIT_BACKUPS[0]).await;
    let mut result = match (primary, extra) {
        (Ok(mut first), Ok(other)) => {
            first.supplement(other);
            first
        }
        (Ok(first), _) => first,
        (_, other) => other?,
    };
    if let Some((source, client)) = custom {
        let ip = result.exit.ip.context("未获得出口 IP")?;
        match source
            .lookup(client, ip)
            .await
            .and_then(|data| result.apply_custom(&data))
        {
            Ok(()) => (),
            Err(_) => {
                result.warning = Some("自定义查询失败或 IP 不匹配，请检查接口、密钥或额度");
                result.score = None;
                result.source = "自定义接口不可用";
            }
        }
    }
    Ok(result)
}

pub(in crate::engine) async fn run(
    rpc: Rpc,
    names: Vec<String>,
    source: Source,
    tx: &mpsc::Sender<Event>,
) -> Result<()> {
    let stamp = rpc.subscribe("route.watch", json!({})).await?.snapshot;
    ensure!(stamp["running"] == true, "请先启动内核");
    let client = if source.endpoint.is_empty() {
        None
    } else {
        Some(
            Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()?,
        )
    };
    let custom = client.as_ref().map(|client| (&source, client));
    let mut jobs = stream::iter(names)
        .map(|name| {
            let rpc = &rpc;
            let stamp = &stamp;
            async move {
                let result = measure(rpc, stamp, &name, custom)
                    .await
                    .map(Box::new)
                    .map_err(|err| err.to_string());
                tokio::time::sleep(Duration::from_millis(400)).await;
                (name, result)
            }
        })
        .buffer_unordered(3);
    while let Some((name, result)) = jobs.next().await {
        let current = rpc.subscribe("route.watch", json!({})).await?.snapshot;
        check_stamp(&stamp, &current)?;
        if tx
            .send(Event::Purity(Update::Measured(name, result)))
            .await
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ip: &str, risk: u64) -> Measurement {
        let data = json!({"ip":ip,"fraudScore":risk,"asOrganization":"Example Network"});
        let exit = parse_exit_response(Target::Exit.url(), &data.to_string()).unwrap();
        Measurement::from_exit(exit, &data)
    }

    #[test]
    fn purity_scores_are_inverted_and_only_merge_matching_ips() {
        let mut result = sample("203.0.113.5", 4);
        assert_eq!(result.score, Some(96));
        assert_eq!(result.operator.as_deref(), Some("Example Network"));
        assert_eq!(sample("203.0.113.6", 100).score, Some(0));
        assert_eq!(sample("203.0.113.6", 125).score, None);
        let mut other = sample("203.0.113.6", 50);
        other.vpn = Some(true);
        result.supplement(other);
        assert_eq!(result.vpn, None);
        assert_eq!(result.score, Some(96));
        assert!(result.warning.is_some());
        assert!(
            result
                .apply_custom(&json!({"ip":"203.0.113.6","fraudScore":18}))
                .is_err()
        );
        assert!(
            result
                .apply_custom(&json!({"ip":"203.0.113.5","fraudScore":-1}))
                .is_err()
        );
        result.apply_custom(&json!({"data":{"ipAddress":"203.0.113.5","abuseConfidenceScore":72,"totalReports":3}})).unwrap();
        assert_eq!(result.score, Some(28));
        assert_eq!(result.reports, Some(3));
        assert_eq!(result.listed, None);
    }

    #[test]
    fn purity_custom_source_requires_https_and_an_ip_parameter() {
        for endpoint in [
            "http://example.org/?ip={ip}",
            "https://{ip}.example.org/",
            "https://example.org/",
            "https://user:pass@example.org/{ip}",
        ] {
            assert!(
                Source {
                    endpoint: endpoint.into(),
                    key: String::new()
                }
                .validate()
                .is_err()
            );
        }
        for endpoint in [
            "https://api.abuseipdb.com/api/v2/check?ipAddress={ip}&maxAgeInDays=90",
            "https://example.org/check/{ip}",
        ] {
            let mut source = Source {
                endpoint: endpoint.into(),
                key: "test".into(),
            };
            assert!(source.validate().is_ok(), "{endpoint}");
            source.key.push('\n');
            assert!(source.validate().is_err());
        }
    }

    #[tokio::test]
    #[ignore = "requires prepared Concord sidecar"]
    async fn loopback_purity_uses_the_requested_node_without_selecting_it() -> Result<()> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let dir = tempfile::tempdir()?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let (core, _) = crate::engine::loopback::start(dir.path(), json!({
            "proxies":[{"name":"Fixture","type":"http","server":"127.0.0.1","port":listener.local_addr()?.port()}],
            "proxy-groups":[{"name":"Choice","type":"select","proxies":["REJECT","Fixture"]}],
            "rules":["MATCH,REJECT"]
        })).await?;
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await?;
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            for method in ["CONNECT ", "GET "] {
                line.clear();
                reader.read_line(&mut line).await?;
                assert!(line.starts_with(method), "{line}");
                while line != "\r\n" {
                    line.clear();
                    assert!(reader.read_line(&mut line).await? > 0);
                }
                if method == "CONNECT " {
                    reader.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
                }
            }
            reader.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ip\":\"203.0.113.9\",\"is_tor\":false,\"is_proxy\":true,\"is_vpn\":false}").await
        });
        let model = core.api.topology().await?;
        assert!(eligible(&model, "Fixture"));
        assert!(!eligible(&model, "Choice") && !eligible(&model, "DIRECT"));
        let rpc = core.api.ipc()?;
        assert!(rpc.supports("probe.outboundIp") && rpc.supports("route.watch"));
        let stamp = rpc.subscribe("route.watch", json!({})).await?.snapshot;
        let report = observe(rpc, &stamp, "Fixture", "http://127.0.0.1:8123/").await?;
        assert_eq!(report.score, Some(80));
        assert!(report.estimated());
        assert_eq!(core.api.topology().await?.proxies["Choice"].now, "REJECT");
        server.await??;
        core.stop().await
    }
}
