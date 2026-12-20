use super::{Catalog, Document, Draft, Kind, string, user_agent};
use crate::storage::DOCUMENT_LIMIT;
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use futures_util::StreamExt;
use reqwest::{
    Client, RequestBuilder, Response,
    header::{AUTHORIZATION, HeaderMap, USER_AGENT},
};
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;

/// Retain the encrypted document in the catalogue. Only the compiled
/// runtime configuration should contain decrypted values.
pub fn profile(text: &str, item: &Value) -> Result<Value> {
    use std::io::Read;
    let input = text.trim_start_matches('\u{feff}').trim_start();
    if !input.starts_with("-----BEGIN AGE ENCRYPTED FILE-----") {
        return super::parse(input);
    }
    let keys = string(item, "ageSecretKey")
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|v| v.starts_with("AGE-SECRET-KEY-1") || v.starts_with("AGE-SECRET-KEY-PQ-1"))
        .take(16)
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(!keys.is_empty(), "此订阅已使用 age 加密，请填写解密私钥");
    let ids = age::IdentityFile::from_buffer(keys.as_bytes())
        .map_err(|_| anyhow::anyhow!("age 私钥格式有误"))?
        .into_identities()
        .map_err(|_| anyhow::anyhow!("无法读取 age 私钥"))?;
    let decryptor = age::Decryptor::new_buffered(age::armor::ArmoredReader::new(input.as_bytes()))
        .map_err(|_| anyhow::anyhow!("age 加密数据格式有误"))?;
    let mut reader = decryptor
        .decrypt(ids.iter().map(|id| id.as_ref() as &dyn age::Identity))
        .map_err(|_| anyhow::anyhow!("age 解密失败，请核对私钥"))?
        .take(DOCUMENT_LIMIT + 1);
    let mut plain = String::new();
    reader
        .read_to_string(&mut plain)
        .map_err(|_| anyhow::anyhow!("age 数据解密失败"))?;
    ensure!(plain.len() as u64 <= DOCUMENT_LIMIT, "解密后的订阅文件过大");
    super::parse(&plain)
}

pub fn parse_url(s: &str) -> Result<Url> {
    let url = Url::parse(s.trim()).context("请输入完整的 HTTP 或 HTTPS 地址")?;
    ensure!(
        matches!(url.scheme(), "https" | "http") && url.host().is_some(),
        "仅支持 HTTP 和 HTTPS 订阅"
    );
    Ok(url)
}

pub async fn read_body(response: Response, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        response.status().is_success(),
        "服务器返回 HTTP {}",
        response.status().as_u16()
    );
    let mut stream = response.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.without_url())?;
        ensure!((out.len() + chunk.len()) as u64 <= limit, "下载文件过大");
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub struct Download {
    pub item: Value,
    pub text: String,
}

async fn fetch_text(request: RequestBuilder) -> Result<(HeaderMap, String)> {
    let response = request
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("订阅下载失败")?;
    let headers = response.headers().clone();
    let text = String::from_utf8(read_body(response, DOCUMENT_LIMIT).await?)
        .context("订阅不是 UTF-8 文本")?;
    Ok((headers, text))
}

/// Recognize only lists of standalone links. An embedded URL in YAML, a
/// provider's error page or a redirect must never replace a valid profile.
pub(crate) fn link_text(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    let text = text.trim_start_matches('\u{feff}');
    let lines = if text.contains("://") {
        Cow::Borrowed(text)
    } else {
        if text.contains(':') || text.trim_start().starts_with("-----BEGIN AGE") {
            return None;
        }
        let compact = text.split_ascii_whitespace().collect::<String>();
        let raw = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
            .iter()
            .find_map(|codec| codec.decode(&compact).ok())?;
        Cow::Owned(String::from_utf8(raw).ok()?)
    };
    let mut found = 0;
    let mut standalone = false;
    for line in lines
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if line.starts_with(['<', '{', '[']) || line.contains(": ") || line.ends_with(':') {
            return None;
        }
        let Some((scheme, body)) = line.split_once("://") else {
            continue;
        };
        if !scheme
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'))
        {
            return None;
        }
        let scheme = scheme.to_ascii_lowercase();
        if matches!(scheme.as_str(), "http" | "https") {
            // Subscription webpages and source URLs are not HTTP proxies.
            standalone |= body.contains('#') || body.contains('@');
            let authority = body.split(['/', '?', '#']).next()?;
            if !authority
                .rsplit_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok_and(|n| n != 0))
                || body
                    .strip_prefix(authority)
                    .is_some_and(|tail| tail.starts_with('/') && tail != "/")
            {
                return None;
            }
        } else {
            standalone = true;
        }
        found += 1;
    }
    (standalone || found > 1).then_some(lines)
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|s| s.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn read_metadata(item: &mut Value, headers: &HeaderMap) {
    if let Some(raw) = header(headers, "subscription-userinfo") {
        let mut extra = json!({});
        for field in raw.split(';') {
            if let Some((k, v)) = field.trim().split_once('=')
                && matches!(k, "upload" | "download" | "total" | "expire")
                && let Ok(v) = v.trim().parse::<u64>()
            {
                extra[k] = json!(v)
            }
        }
        item["extra"] = extra;
    }
    if let Some(s) = header(headers, "profile-web-page-url").filter(|s| parse_url(s).is_ok()) {
        item["home"] = json!(s)
    }
    if item["allowFixedInterval"] != true
        && let Some(hours) = header(headers, "profile-update-interval")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n > 0.)
    {
        item["interval"] = json!((hours * 60.).ceil().clamp(1., 35791.) as u64);
    }
}

pub fn schedule(item: &Value) -> Option<i64> {
    if item["type"] != "remote" || item["autoUpdate"] != true || item["pluginId"].is_string() {
        return None;
    }
    let mins = item["interval"]
        .as_i64()
        .or_else(|| item["interval"].as_str()?.parse().ok())?;
    if mins <= 0 {
        return None;
    }
    Some(
        item["updated"]
            .as_i64()
            .unwrap_or_default()
            .saturating_add(mins.min(35791) * 60_000),
    )
}

impl Download {
    pub async fn fetch(c: &Catalog, kind: Kind, mut item: Value) -> Result<Self> {
        let url = parse_url(string(&item, "url"))?;
        let ms = item["updateTimeout"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| n.min(300) * 1000)
            .or_else(|| c.app["subscriptionTimeout"].as_u64())
            .unwrap_or(30000);
        let timeout = Duration::from_millis(ms.clamp(1000, 300_000));
        let mut builder = Client::builder()
            .no_proxy()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::limited(5));
        if item["useProxy"] == true {
            let port = c.control["mixed-port"]
                .as_u64()
                .filter(|p| *p > 0)
                .context("请先启用混合端口")?;
            builder = builder.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))?);
        }
        let custom_agent = user_agent::effective(c, &item);
        let client = builder.build()?;
        let request = |agent| {
            let mut request = client.get(url.clone()).header(USER_AGENT, agent);
            if let Some(token) = item["authToken"].as_str().filter(|s| !s.is_empty()) {
                request = request.header(AUTHORIZATION, token);
            }
            request
        };
        let started = tokio::time::Instant::now();
        let (mut headers, mut text) = fetch_text(request(
            custom_agent.as_deref().unwrap_or(user_agent::DEFAULT),
        ))
        .await?;
        // Some providers serve node links for the Party UA and full profiles for Mihomo.
        if kind == Kind::Profile
            && custom_agent.is_none()
            && !text.contains("://")
            && link_text(&text).is_some()
        {
            let remaining = timeout.saturating_sub(started.elapsed());
            if !remaining.is_zero()
                && let Ok((new_headers, candidate)) =
                    fetch_text(request("Mihomo").timeout(remaining)).await
                && profile(&candidate, &item).is_ok_and(|v| super::validate_profile(&v).is_ok())
            {
                headers = new_headers;
                text = candidate;
            }
        }
        read_metadata(&mut item, &headers);
        if string(&item, "name").trim().is_empty() {
            item["name"] = json!(url.host_str().unwrap_or("订阅"))
        }
        item["type"] = json!("remote");
        Ok(Self { item, text })
    }

    pub fn apply(self, draft: &mut Draft, kind: Kind) -> Result<String> {
        if let Some(id) = self.item["id"].as_str().map(str::to_owned) {
            *draft.catalog.item_mut(kind, &id)? = self.item;
            let doc = match kind {
                Kind::Profile => Document::Profile(id.clone()),
                Kind::Override => Document::Override(id.clone()),
            };
            draft.edit(&doc, self.text)?;
            Ok(id)
        } else {
            draft.add(kind, self.item, self.text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_detection_keeps_profiles_and_error_pages_out() {
        let raw = "trojan://test@127.0.0.1:443#A\ninvalid\nsocks5://127.0.0.1:1234";
        for encoded in [
            raw.to_string(),
            STANDARD.encode(raw),
            URL_SAFE_NO_PAD.encode(raw),
        ] {
            assert_eq!(link_text(&encoded).as_deref(), Some(raw));
        }
        for bad in [
            "proxies: []\nurl: https://example.invalid",
            "bad",
            "<html>\ntrojan://a@127.0.0.1:443",
            "https://example.invalid",
            "https://example.invalid:1234/error",
            "https://example.invalid:1234",
            "-----BEGIN AGE ENCRYPTED FILE-----",
        ] {
            assert!(link_text(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn retry_retains_first_valid_links_and_headers() -> Result<()> {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let dir = tempfile::tempdir()?;
        let ws = crate::storage::Workspace::open(dir.path().into())?;
        let c = Catalog::load(&ws)?;
        let server = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/feed", server.local_addr()?);
        let links = STANDARD.encode("socks5://127.0.0.1:9999#A");
        let first = links.clone();
        let task = tokio::spawn(async move {
            for (ua, body, quota) in [
                ("mihomo.party", first.as_str(), 123),
                ("Mihomo", "<html>error</html>", 9),
            ] {
                let (mut socket, _) = server.accept().await?;
                let mut buf = [0; 2048];
                let n = socket.read(&mut buf).await?;
                assert!(String::from_utf8_lossy(&buf[..n]).contains(ua));
                socket.write_all(format!("HTTP/1.1 200 OK\r\nSubscription-Userinfo: total={quota}\r\nConnection: close\r\n\r\n{body}").as_bytes()).await?;
            }
            Ok::<_, std::io::Error>(())
        });
        let d = Download::fetch(&c, Kind::Profile, json!({"url":url})).await?;
        assert_eq!(d.text, links);
        assert_eq!(d.item["extra"]["total"], 123);
        task.await??;
        Ok(())
    }

    #[test]
    fn encrypted_yaml_roundtrip() -> Result<()> {
        use age::secrecy::ExposeSecret;
        let sk = age::pq::Identity::generate();
        let ciphertext =
            age::encrypt_and_armor(&sk.to_public(), b"rules: ['MATCH,DIRECT']").unwrap();
        assert!(profile(&ciphertext, &json!({})).is_err());
        let item = json!({"ageSecretKey":sk.to_string().expose_secret()});
        assert_eq!(profile(&ciphertext, &item)?["rules"][0], "MATCH,DIRECT");
        Ok(())
    }

    #[test]
    fn interval_and_quota() {
        let mut h = HeaderMap::new();
        h.insert(
            "subscription-userinfo",
            "upload=11; download=22; total=99; expire=0"
                .parse()
                .unwrap(),
        );
        h.insert("profile-update-interval", "1.5".parse().unwrap());
        let mut item = json!({"type":"remote","updated":1000});
        read_metadata(&mut item, &h);
        assert_eq!(item["extra"]["download"], 22);
        assert_eq!(schedule(&item), None);
        item["autoUpdate"] = json!(true);
        assert_eq!(schedule(&item), Some(5_401_000));
        assert!(parse_url("file:///tmp/test").is_err());
    }
    #[tokio::test]
    async fn remote_import_and_redacted_failures() -> Result<()> {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let dir = tempfile::tempdir()?;
        let ws = crate::storage::Workspace::open(dir.path().into())?;
        let mut draft = Catalog::load(&ws)?.draft();
        let server = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/example?token=private", server.local_addr()?);
        let task = tokio::spawn(async move {
            let (mut client, _) = server.accept().await.unwrap();
            let mut buf = [0; 2048];
            client.readable().await.unwrap();
            let len = client.read(&mut buf).await.unwrap();
            assert!(String::from_utf8_lossy(&buf[..len]).contains("mihomo.party"));
            client.write_all(b"HTTP/1.1 200 OK\r\nProfile-Update-Interval: 6\r\nConnection: close\r\n\r\nproxies: []\nrules: ['MATCH,DIRECT']\n").await.unwrap();
        });
        let item = json!({"url":url,"name":"local test"});
        let d = Download::fetch(&draft.catalog, Kind::Profile, item.clone()).await?;
        assert_eq!(d.item["interval"], 360);
        d.apply(&mut draft, Kind::Profile)?;
        task.await?;
        let err = Download::fetch(&draft.catalog, Kind::Profile, item)
            .await
            .err()
            .unwrap();
        assert!(!format!("{err:#}").contains("private"));
        Ok(())
    }
}
