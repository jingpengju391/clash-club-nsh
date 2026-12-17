//! Owned Mihomo process and private IPC. Configuration is checked in a
//! separate process before a running instance is changed.
mod diagnostic;
use super::api::Api;
#[cfg(target_os = "macos")]
use super::logs::CoreOutput;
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
    pub(super) fn authorized(binary: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        binary.symlink_metadata().is_ok_and(|m| {
            m.is_file() && m.uid() == 0 && m.mode() & 0o4001 == 0o4001 && m.mode() & 0o022 == 0
        })
    }

    pub fn write_config(&self, text: &str) -> Result<()> {
        atomic_write(&self.config(), text.as_bytes())
    }
}

pub struct Process {
    child: Child,
    #[cfg(target_os = "macos")]
    output: Option<CoreOutput>,
    pub api: Api,
    pub files: CoreFiles,
    pub version: String,
    pub(super) standby: bool,
    pub(super) mixed_ready: bool,
    #[cfg(unix)]
    _socket_dir: tempfile::TempDir,
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Port {
    number: u16,
    udp: bool,
}

#[cfg(not(target_os = "macos"))]
impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let protocol = if self.udp { "UDP" } else { "TCP" };
        write!(f, "{protocol} 端口 {}", self.number)
    }
}

#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
pub(super) struct Occupied(Vec<Port>);

#[cfg(not(target_os = "macos"))]
impl std::fmt::Display for Occupied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} 已被占用，请关闭占用程序或在「内核设置」更换端口",
            self.0[0]
        )
    }
}

#[cfg(not(target_os = "macos"))]
impl std::error::Error for Occupied {}

impl Process {
    // Mihomo can report a version even when a listener failed to bind.
    // Check new ports before activation and the live configuration afterwards.
    #[cfg(not(target_os = "macos"))]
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

    pub(super) async fn reload_verified(&mut self, cfg: &Value, require_mixed: bool) -> Result<()> {
        self.api.reload(&self.files.config()).await?;
        self.verify(cfg, require_mixed).await
    }

    pub(super) async fn verify(&mut self, cfg: &Value, require_mixed: bool) -> Result<()> {
        let current: Value = self.api.get("/configs").await?;
        if cfg["tun"]["enable"] == true && current["tun"]["enable"] != true {
            #[cfg(target_os = "macos")]
            if CoreFiles::authorized(&self.files.binary) {
                bail!("内核已授权，但虚拟网卡未启用。请检查网卡设备名和其他 VPN 是否冲突。");
            }
            #[cfg(target_os = "macos")]
            anyhow::bail!(
                "虚拟网卡未启用。请使用已获 TUN 权限的内核，并检查其他 VPN 是否占用网卡。系统代理助手仅负责代理设置。"
            );
            #[cfg(not(target_os = "macos"))]
            anyhow::bail!("虚拟网卡未启用，请检查系统权限");
        }
        // On macOS Mihomo keeps the controller alive if an individual listener fails.
        // Check the actual mixed listener only when it will carry system traffic.
        #[cfg(not(target_os = "macos"))]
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
        // A successful TCP connection can belong to another client. The private
        // controller reports zero when Mihomo failed to bind the requested port.
        let port = cfg["mixed-port"].as_u64().unwrap_or(0);
        let ready = port > 0 && current["mixed-port"] == port;
        #[cfg(target_os = "macos")]
        let ready = ready
            && (!current["allow-lan"]
                .as_bool()
                .unwrap_or(cfg["allow-lan"] == true)
                || matches!(
                    current["bind-address"]
                        .as_str()
                        .or_else(|| cfg["bind-address"].as_str()),
                    None | Some("*" | "127.0.0.1" | "0.0.0.0")
                ));
        self.mixed_ready = ready;
        ensure!(
            !require_mixed || ready,
            "Mihomo 未能监听本机混合端口 {port}，请检查端口占用和绑定地址后重试"
        );
        Ok(())
    }

    pub(super) async fn start_verified(
        files: CoreFiles,
        cfg: &Value,
        standby: bool,
        require_mixed: bool,
        #[cfg(target_os = "macos")] output: CoreOutput,
    ) -> Result<Self> {
        let mut process = Self::spawn(
            files,
            #[cfg(target_os = "macos")]
            Some(output),
        )
        .await?;
        process.standby = standby;
        if let Err(error) = process.verify(cfg, require_mixed).await {
            // Wait for the failed candidate to release its ports and routes
            // before starting the previous core.
            process.stop().await?;
            return Err(error);
        }
        Ok(process)
    }

    pub async fn start(files: CoreFiles) -> Result<Self> {
        Self::spawn(
            files,
            #[cfg(target_os = "macos")]
            None,
        )
        .await
    }

    async fn spawn(
        files: CoreFiles,
        #[cfg(target_os = "macos")] output: Option<CoreOutput>,
    ) -> Result<Self> {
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
        #[cfg(target_os = "macos")]
        if output.is_some() {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        let child = cmd.spawn().context("无法启动 Mihomo")?;
        #[cfg(target_os = "macos")]
        let child = {
            let mut child = child;
            if let Some(log) = &output {
                log.capture(child.stdout.take().unwrap(), "stdout");
                log.capture(child.stderr.take().unwrap(), "stderr");
            }
            child
        };
        let mut core = Self {
            child,
            #[cfg(target_os = "macos")]
            output,
            api: Api::new(path),
            files,
            version: String::new(),
            standby: false,
            mixed_ready: false,
            #[cfg(unix)]
            _socket_dir: dir,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut wait = Duration::from_millis(30);
        loop {
            if let Some(status) = core.child.try_wait()? {
                #[cfg(target_os = "macos")]
                if let Some(log) = &core.output {
                    log.exit(status).await;
                }
                bail!("内核启动时退出 ({status})，请检查配置和内核日志")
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
        let status = self.child.wait().await?;
        #[cfg(target_os = "macos")]
        if let Some(log) = &self.output {
            log.exit(status).await;
        }
        Ok(status)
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
