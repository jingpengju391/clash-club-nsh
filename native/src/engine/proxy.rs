//! The native app only releases a proxy it enabled and which still points
//! to its own listener. A different proxy is left alone, even on shutdown.
use crate::config::{Catalog, array, string};
use anyhow::{Context, Result, ensure};
use std::time::Duration;
use tokio::{net::TcpListener, task::JoinHandle, time::timeout};

#[derive(Clone, PartialEq, Debug)]
enum Setting {
    Off,
    Manual(u16),
    Pac(String),
    Other,
}

pub struct Lease {
    setting: Setting,
    server: Option<JoinHandle<()>>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            server.abort()
        }
    }
}

fn pac_script(c: &Catalog, port: u16) -> String {
    let raw = string(&c.app["sysProxy"], "pacScript");
    let raw = if raw.is_empty() {
        r#"function FindProxyForURL(url, host) {return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT";}"#
    } else {
        raw
    };
    raw.replace("%mixed-port%", &port.to_string())
}

async fn serve_pac(body: String) -> Result<(String, JoinHandle<()>)> {
    use http_body_util::Full;
    use hyper::body::Bytes;
    use hyper::{
        Request, Response, StatusCode, body::Incoming, server::conn::http1, service::service_fn,
    };
    use hyper_util::rt::TokioIo;
    let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}/pac", socket.local_addr()?);
    let body = Bytes::from(body);
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = socket.accept().await {
            let bytes = body.clone();
            let service = service_fn(move |req: Request<Incoming>| {
                let bytes = bytes.clone();
                async move {
                    let mut response = Response::new(Full::new(Bytes::new()));
                    if req.method() == hyper::Method::GET && req.uri().path() == "/pac" {
                        response.headers_mut().insert(
                            "Content-Type",
                            hyper::header::HeaderValue::from_static(
                                "application/x-ns-proxy-autoconfig",
                            ),
                        );
                        *response.body_mut() = Full::new(bytes);
                    } else {
                        *response.status_mut() = StatusCode::NOT_FOUND;
                    }
                    Ok::<_, std::convert::Infallible>(response)
                }
            });
            let _ = timeout(
                Duration::from_secs(2),
                http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), service),
            )
            .await;
        }
    });
    Ok((url, task))
}

impl Lease {
    pub async fn prepare(c: &Catalog) -> Result<Self> {
        let port = c.control["mixed-port"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= 65535)
            .context("请先启用混合端口")? as u16;
        ensure!(
            platform::current().await? == Setting::Off,
            "系统中已有代理，请先关闭原代理再启用"
        );
        timeout(
            Duration::from_secs(2),
            tokio::net::TcpStream::connect(("127.0.0.1", port)),
        )
        .await?
        .context("混合端口不可用")?;
        let lease = if c.app["sysProxy"]["mode"] == "auto" {
            let (url, server) = serve_pac(pac_script(c, port)).await?;
            Self {
                setting: Setting::Pac(url),
                server: Some(server),
            }
        } else {
            Self {
                setting: Setting::Manual(port),
                server: None,
            }
        };
        Ok(lease)
    }

    pub async fn apply(&self, c: &Catalog) -> Result<()> {
        let bypass = array(&c.app["sysProxy"], "bypass")
            .iter()
            .filter_map(|s| s.as_str())
            .collect::<Vec<_>>();
        let default = [
            "localhost",
            "127.0.0.1",
            "192.168.0.0/16",
            "10.0.0.0/8",
            "172.16.0.0/12",
            "*.local",
            "<local>",
        ];
        platform::set(
            &self.setting,
            if bypass.is_empty() { &default } else { &bypass },
        )
        .await?;
        ensure!(
            platform::current().await? == self.setting,
            "系统未应用代理设置"
        );
        Ok(())
    }

    pub async fn release(&self) -> Result<()> {
        if platform::current().await? == self.setting {
            platform::set(&Setting::Off, &[]).await?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use crate::engine::api::Api;
    use hyper::Method;
    use serde_json::json;

    pub(super) fn parse(raw: &str) -> Setting {
        let fields: std::collections::HashMap<_, _> = raw
            .lines()
            .filter_map(|l| l.trim().split_once(" : "))
            .collect();
        let get = |key: &str| fields.get(key).copied().unwrap_or("");
        let mut status = Setting::Off;
        if get("ProxyAutoDiscoveryEnable") == "1" {
            return Setting::Other;
        }
        if get("ProxyAutoConfigEnable") == "1" {
            status = Setting::Pac(get("ProxyAutoConfigURLString").into())
        }
        for scheme in ["HTTP", "HTTPS", "SOCKS"] {
            if get(&format!("{scheme}Enable")) != "1" {
                continue;
            }
            if get(&format!("{scheme}Proxy")) != "127.0.0.1" {
                return Setting::Other;
            }
            let Ok(p) = get(&format!("{scheme}Port")).parse() else {
                return Setting::Other;
            };
            if status != Setting::Off && status != Setting::Manual(p) {
                return Setting::Other;
            }
            status = Setting::Manual(p);
        }
        status
    }

    pub(super) async fn current() -> Result<Setting> {
        let out = tokio::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .await?;
        ensure!(out.status.success(), "无法读取系统代理状态");
        Ok(parse(&String::from_utf8_lossy(&out.stdout)))
    }

    pub(super) async fn set(to: &Setting, bypass: &[&str]) -> Result<()> {
        let api = Api::new("/tmp/mihomo-party-helper.sock".into());
        let (method, path, body) = match to {
            Setting::Manual(p) => (
                Method::POST,
                "/global",
                Some(json!({"host":"127.0.0.1","port":p.to_string(),"bypass":bypass.join(",")})),
            ),
            Setting::Pac(url) => (Method::POST, "/pac", Some(json!({"url":url}))),
            Setting::Off => (Method::GET, "/off", None),
            Setting::Other => anyhow::bail!("不能更改其他系统代理"),
        };
        timeout(Duration::from_secs(3), api.request(method, path, body))
            .await?
            .context("请先安装并启动 Clash Party 的系统代理 Helper")?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    async fn g(args: &[&str]) -> Result<String> {
        let output = tokio::process::Command::new("gsettings")
            .args(args)
            .output()
            .await?;
        ensure!(output.status.success(), "无法更新 GNOME 代理");
        Ok(String::from_utf8(output.stdout)?
            .trim()
            .trim_matches('\'')
            .into())
    }
    const ROOT: &str = "org.gnome.system.proxy";
    pub(super) async fn current() -> Result<Setting> {
        match g(&["get", ROOT, "mode"]).await?.as_str() {
            "none" => Ok(Setting::Off),
            "auto" => Ok(Setting::Pac(g(&["get", ROOT, "autoconfig-url"]).await?)),
            "manual" => {
                let mut port = None;
                for kind in ["http", "https", "socks"] {
                    let key = format!("{ROOT}.{kind}");
                    if g(&["get", &key, "host"]).await? != "127.0.0.1" {
                        return Ok(Setting::Other);
                    }
                    let p = g(&["get", &key, "port"]).await?.parse::<u16>()?;
                    if port.is_some_and(|v| v != p) {
                        return Ok(Setting::Other);
                    }
                    port = Some(p);
                }
                Ok(Setting::Manual(port.context("未读取到端口")?))
            }
            _ => Ok(Setting::Other),
        }
    }
    pub(super) async fn set(to: &Setting, bypass: &[&str]) -> Result<()> {
        let mode = match to {
            Setting::Manual(p) => {
                for kind in ["http", "https", "socks"] {
                    let key = format!("{ROOT}.{kind}");
                    g(&["set", &key, "host", "127.0.0.1"]).await?;
                    g(&["set", &key, "port", &p.to_string()]).await?;
                }
                g(&["set", ROOT, "ignore-hosts", &serde_json::to_string(bypass)?]).await?;
                "manual"
            }
            Setting::Pac(url) => {
                g(&["set", ROOT, "autoconfig-url", url]).await?;
                "auto"
            }
            Setting::Off => "none",
            Setting::Other => anyhow::bail!("无法修改系统代理"),
        };
        g(&["set", ROOT, "mode", mode]).await?;
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_registry::CURRENT_USER;
    use windows_sys::Win32::Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
    };
    const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Internet Settings";
    pub(super) async fn current() -> Result<Setting> {
        let key = CURRENT_USER.open(KEY)?;
        let url = key.get_string("AutoConfigURL").unwrap_or_default();
        let manual = key.get_u32("ProxyEnable").unwrap_or_default() != 0;
        if !url.is_empty() {
            return Ok(if manual {
                Setting::Other
            } else {
                Setting::Pac(url)
            });
        }
        if !manual {
            return Ok(Setting::Off);
        }
        Ok(key
            .get_string("ProxyServer")?
            .strip_prefix("127.0.0.1:")
            .and_then(|s| s.parse().ok())
            .map_or(Setting::Other, Setting::Manual))
    }
    pub(super) async fn set(to: &Setting, bypass: &[&str]) -> Result<()> {
        let key = CURRENT_USER.create(KEY)?;
        match to {
            Setting::Manual(port) => {
                key.set_string("ProxyServer", format!("127.0.0.1:{port}"))?;
                key.set_string("ProxyOverride", bypass.join(";"))?;
                key.set_u32("ProxyEnable", 1)?;
            }
            Setting::Pac(url) => key.set_string("AutoConfigURL", url)?,
            Setting::Off => {
                key.set_u32("ProxyEnable", 0)?;
                if key.get_string("AutoConfigURL").is_ok() {
                    key.remove_value("AutoConfigURL")?;
                }
            }
            Setting::Other => anyhow::bail!("无法修改系统代理"),
        }
        for option in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
            // SAFETY: both process-wide WinINet notifications take no data.
            unsafe {
                InternetSetOptionW(std::ptr::null(), option, std::ptr::null(), 0);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn does_not_take_over_other_proxy() {
        assert_eq!(
            platform::parse("HTTPEnable : 1\n HTTPProxy : 127.0.0.1\n HTTPPort : 7890"),
            Setting::Manual(7890)
        );
        assert_eq!(
            platform::parse("HTTPEnable : 1\nHTTPProxy : remote"),
            Setting::Other
        );
        assert_eq!(platform::parse("HTTPEnable : 0"), Setting::Off);
    }
    #[tokio::test]
    async fn serves_pac_on_loopback_only() -> Result<()> {
        let (url, server) = serve_pac("test".into()).await?;
        let http = reqwest::Client::builder().no_proxy().build()?;
        assert_eq!(http.get(&url).send().await?.text().await?, "test");
        assert_eq!(
            http.get(url.replace("/pac", "/other"))
                .send()
                .await?
                .status(),
            404
        );
        server.abort();
        Ok(())
    }
}
