//! Owned Mihomo process and private IPC. Configuration is checked in a
//! separate process before a running instance is changed.
#[cfg(target_os = "macos")]
mod conflict;
mod diagnostic;
#[cfg(target_os = "macos")]
pub(super) use conflict::CoreConflict;

use super::api::Api;
use crate::{
    config::{Catalog, core::Core, yaml},
    storage::{Workspace, atomic_write, child, private_dir},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    time::{Instant, sleep, timeout},
};

#[derive(Clone)]
pub struct CoreFiles {
    pub binary: PathBuf,
    pub dir: PathBuf,
}

impl CoreFiles {
    pub fn locate(ws: &Workspace, assets: &Path, c: &Catalog) -> Result<Self> {
        let binary = Core::from_id(c.core())?.binary(&ws.root, assets)?;
        let dir = if c.app["diffWorkDir"] == true && !c.current().is_empty() {
            child(
                &ws.root,
                &format!("work/{}", crate::storage::checked_id(c.current())?),
            )?
        } else {
            child(&ws.root, "work")?
        };
        private_dir(&dir)?;
        for filename in [
            "country.mmdb",
            "geoip.metadb",
            "geosite.dat",
            "geoip.dat",
            "ASN.mmdb",
            "Model.bin",
        ] {
            let target = child(&dir, filename)?;
            let path = assets.join("files").join(filename);
            if !target.try_exists()? && path.is_file() {
                let temp = tempfile::NamedTempFile::new_in(&dir)?;
                fs::copy(path, temp.path())?;
                temp.persist_noclobber(target)?;
            }
        }
        Ok(Self { binary, dir })
    }

    pub fn config(&self) -> PathBuf {
        self.dir.join("config.yaml")
    }

    fn command(&self) -> Command {
        // Mihomo joins GeoIP and cache names with '/'. Windows rejects that
        // separator under the \\?\ prefix returned by canonicalize(). Keep
        // canonical paths inside the workspace for transaction paths.
        let dir = dunce::simplified(&self.dir);
        let mut command = Command::new(&self.binary);
        command
            .arg("-d")
            .arg(dir)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        command
    }

    pub async fn check(&self, config: &Value) -> Result<String> {
        let text = yaml(config)?;
        let mut pending = tempfile::Builder::new()
            .prefix("test-")
            .suffix(".yaml")
            .tempfile_in(&self.dir)?;
        pending.write_all(text.as_bytes())?;
        let path = pending.into_temp_path();
        let mut command = self.command();
        command.args(["-t", "-f"]).arg(dunce::simplified(&path));
        timeout(Duration::from_secs(30), diagnostic::check(command))
            .await
            .context("内核检查超时，请确认规则文件与网络可用")??;
        Ok(text)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn is_admin(&self) -> bool {
        self.binary.ends_with(super::smart_tun::GATE)
    }

    pub(super) async fn preflight(&self, cfg: &Value, previous: Option<&Value>) -> Result<()> {
        let result = Process::preflight(cfg, previous);
        #[cfg(target_os = "macos")]
        if self.is_admin()
            && let Err(error) = &result
            && let Some(Occupied(ports)) = error.downcast_ref()
        {
            let scope = if cfg["allow-lan"] == true {
                "any"
            } else {
                "local"
            };
            let mut blocked = Vec::new();
            for port in ports {
                if port.udp {
                    blocked.push(*port);
                    continue;
                }
                // Only an approved Smart can reuse another uid's draining TCP port.
                let status = timeout(
                    Duration::from_secs(2),
                    Command::new(&self.binary)
                        .args(["--check-tcp", scope, &port.number.to_string()])
                        .kill_on_drop(true)
                        .status(),
                )
                .await
                .context("Smart 端口检查超时")??;
                match status.code() {
                    Some(0) => (),
                    Some(2) => blocked.push(*port),
                    _ => bail!("Smart 管理员权限检查失败，请在「内核设置」重新授权"),
                }
            }
            if blocked.is_empty() {
                return Ok(());
            }
            return Err(Occupied(blocked).into());
        }
        result
    }

    pub fn write_config(&self, text: &str) -> Result<()> {
        atomic_write(&self.config(), text.as_bytes())
    }
}

pub struct Process {
    child: Child,
    pub api: Api,
    pub files: CoreFiles,
    pub version: String,
    pub(super) standby: bool,
    #[cfg(unix)]
    _socket_dir: tempfile::TempDir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Port {
    number: u16,
    udp: bool,
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let protocol = if self.udp { "UDP" } else { "TCP" };
        write!(f, "{protocol} 端口 {}", self.number)
    }
}

#[derive(Debug)]
pub(super) struct Occupied(Vec<Port>);

impl std::fmt::Display for Occupied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} 已被占用，请关闭占用程序或在「内核设置」更换端口",
            self.0[0]
        )
    }
}

impl std::error::Error for Occupied {}

impl Process {
    // Mihomo can report a version even when a listener failed to bind.
    // Check new ports before activation and the live configuration afterwards.
    pub fn preflight(cfg: &Value, previous: Option<&Value>) -> Result<()> {
        let mut occupied = Vec::new();
        for k in ["mixed-port", "port", "socks-port"] {
            let Some(p) = cfg[k].as_u64().filter(|n| *n > 0) else {
                continue;
            };
            if previous.is_some_and(|old| {
                ["mixed-port", "port", "socks-port"]
                    .iter()
                    .any(|key| old[*key] == p)
            }) {
                continue;
            }
            let port = u16::try_from(p)?;
            let addr = if cfg["allow-lan"] == true {
                "0.0.0.0"
            } else {
                "127.0.0.1"
            };
            // Check every requested listener before releasing another
            // core. A second port could belong to an unrelated application.
            let mut check = |udp, result: std::io::Result<()>| -> Result<()> {
                let endpoint = Port { number: port, udp };
                match result {
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => occupied.push(endpoint),
                    other => other.with_context(|| format!("{endpoint} 不可用，请修改内核设置"))?,
                }
                Ok(())
            };
            check(false, std::net::TcpListener::bind((addr, port)).map(drop))?;
            if k != "port" {
                check(true, std::net::UdpSocket::bind((addr, port)).map(drop))?;
            }
        }
        if !occupied.is_empty() {
            return Err(Occupied(occupied).into());
        }
        Ok(())
    }

    pub async fn verify(&self, cfg: &Value) -> Result<()> {
        let current: Value = self.api.get("/configs").await?;
        if cfg["tun"]["enable"] == true && current["tun"]["enable"] != true {
            #[cfg(target_os = "macos")]
            if self.files.is_admin() {
                bail!("Smart 已授权，但虚拟网卡未启用。请检查网卡设备名和其他 VPN 是否冲突。");
            }
            #[cfg(target_os = "macos")]
            anyhow::bail!(
                "虚拟网卡未启用。请使用已获 TUN 权限的内核，并检查其他 VPN 是否占用网卡。系统代理助手仅负责代理设置。"
            );
            #[cfg(not(target_os = "macos"))]
            anyhow::bail!("虚拟网卡未启用，请检查系统权限");
        }
        for key in ["mixed-port", "port", "socks-port"] {
            if let Some(port) = cfg[key].as_u64().filter(|n| *n > 0) {
                ensure!(current[key] == port, "内核未启用 {key} 端口 {port}");
                if cfg["allow-lan"] != true
                    || matches!(
                        cfg["bind-address"].as_str(),
                        None | Some("*" | "127.0.0.1" | "0.0.0.0")
                    )
                {
                    timeout(
                        Duration::from_millis(750),
                        tokio::net::TcpStream::connect(("127.0.0.1", port as u16)),
                    )
                    .await
                    .with_context(|| format!("连接本机内核端口 {port} 超时"))?
                    .with_context(|| format!("内核未能监听端口 {port}"))?;
                }
            }
        }
        Ok(())
    }

    pub(super) async fn start_verified(
        files: CoreFiles,
        cfg: &Value,
        standby: bool,
    ) -> Result<Self> {
        let mut process = Self::start(files).await?;
        process.standby = standby;
        if let Err(error) = process.verify(cfg).await {
            // Wait for the failed candidate to release its ports and routes
            // before starting the previous core.
            process.stop().await?;
            return Err(error);
        }
        Ok(process)
    }

    pub async fn start(files: CoreFiles) -> Result<Self> {
        #[cfg(unix)]
        let dir = {
            use std::os::unix::fs::PermissionsExt;

            tempfile::Builder::new()
                .prefix("party-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in("/tmp")?
        };
        #[cfg(unix)]
        let path = dir.path().join("api.sock");
        #[cfg(windows)]
        let path = PathBuf::from(format!(
            r"\\.\pipe\ClashPartyNative-{}",
            uuid::Uuid::new_v4()
        ));
        let mut cmd = files.command();
        cmd.arg(if cfg!(windows) {
            "-ext-ctl-pipe"
        } else {
            "-ext-ctl-unix"
        })
        .arg(&path);
        let child = cmd.spawn().context("无法启动 Mihomo")?;
        let mut core = Self {
            child,
            api: Api::new(path),
            files,
            version: String::new(),
            standby: false,
            #[cfg(unix)]
            _socket_dir: dir,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut wait = Duration::from_millis(30);
        loop {
            if let Some(status) = core.child.try_wait()? {
                #[cfg(target_os = "macos")]
                if core.files.is_admin() {
                    bail!(
                        "Smart 启动时退出 ({status})。请检查配置，若刚更新 NSH，请在「内核设置」重新授权。"
                    );
                }
                bail!("内核启动时退出 ({status})")
            }
            if let Ok(Ok(version)) = timeout(Duration::from_secs(1), core.api.version()).await {
                core.version = version;
                return Ok(core);
            }
            if Instant::now() >= deadline {
                core.stop().await?;
                bail!("内核启动超时，未能连接本地控制接口")
            }
            sleep(wait).await;
            wait = (wait * 2).min(Duration::from_millis(400));
        }
    }

    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub async fn wait(&mut self) -> Result<std::process::ExitStatus> {
        Ok(self.child.wait().await?)
    }

    pub async fn stop(mut self) -> Result<()> {
        if self.child.try_wait()?.is_some() {
            return Ok(());
        }
        #[cfg(unix)]
        if let Some(id) = self.child.id() {
            // Let Mihomo tear down its TUN routes and flush its cache first.
            // SAFETY: child has not been reaped, so its PID cannot be reused.
            unsafe {
                libc::kill(id as libc::pid_t, libc::SIGTERM);
            }
            if timeout(Duration::from_secs(3), self.child.wait())
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        self.child.kill().await?;
        Ok(())
    }
}
