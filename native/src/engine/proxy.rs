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
    previous: Setting,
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

fn mixed_port(c: &Catalog) -> Result<u16> {
    c.control["mixed-port"]
        .as_u64()
        .filter(|v| *v > 0 && *v <= 65535)
        .map(|port| port as u16)
        .context("请先启用混合端口")
}

fn can_replace(current: &Setting, interactive: bool) -> Result<()> {
    ensure!(
        *current == Setting::Off || (interactive && !matches!(current, Setting::Other)),
        "系统代理设置已变更，请检查系统网络设置"
    );
    Ok(())
}

impl Lease {
    pub(super) async fn preflight(c: &Catalog, interactive: bool) -> Result<()> {
        mixed_port(c)?;
        can_replace(&platform::current().await?, interactive)?;
        #[cfg(target_os = "macos")]
        platform::check_helper().await?;
        Ok(())
    }

    pub(super) async fn prepare(c: &Catalog, interactive: bool) -> Result<Self> {
        let port = mixed_port(c)?;
        let previous = platform::current().await?;
        can_replace(&previous, interactive)?;
        let lease = if c.app["sysProxy"]["mode"] == "auto" {
            let (url, server) = serve_pac(pac_script(c, port)).await?;
            Self {
                setting: Setting::Pac(url),
                previous,
                server: Some(server),
            }
        } else {
            Self {
                setting: Setting::Manual(port),
                previous,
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
        // Manual and PAC are separate OS flags. Clear the old mode only
        // when switching modes, after verifying the new listener.
        if matches!(
            (&self.previous, &self.setting),
            (Setting::Pac(_), Setting::Manual(_)) | (Setting::Manual(_), Setting::Pac(_))
        ) {
            platform::set(&Setting::Off, &[]).await?;
        }
        let bypass: &[&str] = if bypass.is_empty() { &default } else { &bypass };
        let mut timing = super::timing::Timing::start();
        platform::set(&self.setting, bypass).await?;
        timing.mark("proxy.apply");
        #[cfg(target_os = "macos")]
        platform::verify_state(&self.setting, true).await?;
        #[cfg(not(target_os = "macos"))]
        ensure!(
            platform::current().await? == self.setting,
            "系统未应用代理设置"
        );
        timing.mark("proxy.confirm");
        Ok(())
    }

    pub async fn release(&self) -> Result<()> {
        let mut timing = super::timing::Timing::start();
        if platform::current().await? == self.setting {
            platform::set(&Setting::Off, &[]).await?;
            timing.mark("proxy.release");
            #[cfg(target_os = "macos")]
            platform::verify_state(&self.setting, false).await?;
            timing.mark("proxy.restore");
        }
        Ok(())
    }

    pub async fn rollback(&self) -> Result<()> {
        if self.previous == self.setting {
            return Ok(());
        }
        self.release().await?;
        if self.previous != Setting::Off && platform::current().await? == Setting::Off {
            platform::set(&self.previous, &[]).await?;
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
tokio::task_local! {
    static TEST_PROXY: std::cell::RefCell<Setting>;
}

#[cfg(all(test, target_os = "macos"))]
pub(super) async fn with_test_proxy<F: Future>(test: F) -> F::Output {
    TEST_PROXY.scope(Setting::Manual(8000).into(), test).await
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use crate::engine::api::Api;
    use hyper::Method;
    use serde_json::json;

    const HELPER: &str = "/tmp/mihomo-party-helper.sock";

    // configd updates the effective proxy after accepting the new preferences.
    pub(super) async fn verify_state(ours: &Setting, enable: bool) -> Result<()> {
        for wait in [0, 25, 50, 100, 150, 250, 400] {
            if wait != 0 {
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
            if (current().await? == *ours) == enable {
                return Ok(());
            }
        }
        anyhow::bail!("系统未应用代理设置，请检查 macOS 网络设置")
    }

    pub(super) async fn check_helper() -> Result<()> {
        #[cfg(test)]
        if TEST_PROXY.try_with(|_| ()).is_ok() {
            return Ok(());
        }
        timeout(
            Duration::from_secs(2),
            tokio::net::UnixStream::connect(HELPER),
        )
        .await
        .context("连接系统代理助手超时")?
        .context("无法连接系统代理助手，请使用 macOS PKG 重新安装 Clash Club")?;
        Ok(())
    }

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
        #[cfg(test)]
        if let Ok(current) = TEST_PROXY.try_with(|v| v.borrow().clone()) {
            return Ok(current);
        }
        let out = tokio::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .await?;
        ensure!(out.status.success(), "无法读取系统代理状态");
        Ok(parse(&String::from_utf8_lossy(&out.stdout)))
    }

    #[cfg(test)]
    pub(super) async fn set(to: &Setting, _: &[&str]) -> Result<()> {
        TEST_PROXY
            .try_with(|v| v.replace(to.clone()))
            .map(drop)
            .context("unit tests must use an isolated system proxy")
    }

    #[cfg(not(test))]
    pub(super) async fn set(to: &Setting, bypass: &[&str]) -> Result<()> {
        let api = Api::new(HELPER.into());
        set_with_helper(&api, to, bypass).await
    }

    async fn set_with_helper(api: &Api, to: &Setting, bypass: &[&str]) -> Result<()> {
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
        // Helper updates network services one by one. A shorter outer timeout
        // starts rollback while the original request is still changing macOS.
        if let Err(error) = api.request(method, path, body).await {
            if error.is::<tokio::time::error::Elapsed>() {
                anyhow::bail!("系统代理助手响应超时，请检查 macOS 网络设置中的代理状态");
            }
            return Err(error.context("系统代理设置失败，请检查系统代理助手是否已启动"));
        }
        Ok(())
    }

    #[cfg(test)]
    #[tokio::test]
    async fn waits_for_helper_to_finish_updating_network_services() -> Result<()> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::UnixListener;

        let dir = tempfile::tempdir_in("/tmp")?;
        let socket = dir.path().join("helper.sock");
        let listener = UnixListener::bind(&socket)?;
        let api = Api::new(socket);
        let server = async {
            let (mut stream, _) = listener.accept().await?;
            let mut lines = BufReader::new(&mut stream).lines();
            assert_eq!(
                lines.next_line().await?.as_deref(),
                Some("GET /off HTTP/1.1")
            );
            while lines
                .next_line()
                .await?
                .is_some_and(|line| !line.is_empty())
            {}
            tokio::time::sleep(Duration::from_millis(3200)).await;
            stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").await?;
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(set_with_helper(&api, &Setting::Off, &[]), server)?;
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
    fn detects_local_and_unmanaged_proxy_settings() {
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
    #[test]
    fn only_an_explicit_switch_can_replace_an_existing_local_proxy() {
        for interactive in [false, true] {
            assert!(can_replace(&Setting::Off, interactive).is_ok());
            assert!(can_replace(&Setting::Other, interactive).is_err());
            for current in [
                Setting::Manual(7890),
                Setting::Pac("http://127.0.0.1:8080/pac".into()),
            ] {
                assert_eq!(can_replace(&current, interactive).is_ok(), interactive);
            }
        }
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn rollback_preserves_existing_and_subsequently_changed_settings() -> Result<()> {
        with_test_proxy(async {
            let mut lease = Lease {
                previous: Setting::Manual(8000),
                setting: Setting::Manual(8000),
                server: None,
            };
            lease.rollback().await?;
            assert_eq!(platform::current().await?, lease.previous);
            lease.setting = Setting::Pac("http://127.0.0.1:8080/pac".into());
            platform::set(&lease.setting, &[]).await?;
            lease.rollback().await?;
            assert_eq!(platform::current().await?, lease.previous);
            platform::set(&Setting::Manual(8111), &[]).await?;
            lease.rollback().await?;
            assert_eq!(platform::current().await?, Setting::Manual(8111));
            Ok(())
        })
        .await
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
