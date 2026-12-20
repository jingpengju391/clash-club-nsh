//! Owned core process, private IPC and runtime configuration checks.
pub mod concord;
mod diagnostic;
pub mod rpc;
use super::api::Api;
#[cfg(target_os = "macos")]
use super::logs::CoreOutput;
use crate::{
    config::{Catalog, core::Core, yaml},
    storage::{Workspace, atomic_write, child, private_dir},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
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
    pub is_concord: bool,
    selections: Option<PathBuf>,
}

impl CoreFiles {
    pub fn locate(ws: &Workspace, assets: &Path, c: &Catalog) -> Result<Self> {
        let core = Core::from_id(c.core())?;
        let binary = core.binary(&ws.root, assets)?;
        let is_concord = core.is_concord()
            || binary
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("concord"));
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
        Ok(Self {
            binary,
            dir,
            is_concord,
            selections: if is_concord
                && !c.current().is_empty()
                && c.control["profile"]["store-selected"] != false
            {
                Some(child(
                    &ws.root,
                    &format!(
                        "selections/{}.json",
                        crate::storage::checked_id(c.current())?
                    ),
                )?)
            } else {
                None
            },
        })
    }

    pub fn config(&self) -> PathBuf {
        self.dir.join("config.yaml")
    }

    fn base_command(&self) -> Command {
        let dir = dunce::simplified(&self.dir);
        let mut command = Command::new(&self.binary);
        command
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        command
    }

    fn command(&self) -> Command {
        // Mihomo joins GeoIP and cache names with '/'. Windows rejects that
        // separator under the \\?\ prefix returned by canonicalize(). Keep
        // canonical paths inside the workspace for transaction paths.
        let dir = dunce::simplified(&self.dir);
        let mut command = self.base_command();
        command.arg("-d").arg(dir);
        command
    }

    pub async fn check(&self, config: &Value) -> Result<String> {
        self.check_with(config, None).await
    }

    pub(super) async fn check_with(
        &self,
        config: &Value,
        running: Option<&mut Process>,
    ) -> Result<String> {
        let text = yaml(config)?;
        let mut pending = tempfile::Builder::new()
            .prefix("test-")
            .suffix(".yaml")
            .tempfile_in(&self.dir)?;
        pending.write_all(text.as_bytes())?;
        let path = pending.into_temp_path();
        if self.is_concord {
            let dir = dunce::simplified(&self.dir);
            let check_path = dunce::simplified(&path);
            let result = timeout(Duration::from_secs(30), async {
                let check_res = if let Some(process) = running
                    && process.files.binary == self.binary
                    && process.files.dir == self.dir
                    && let Some(rpc) = &mut process.rpc
                    && rpc.supports("config.validate")
                {
                    Self::validate(rpc, check_path).await
                } else {
                    let (mut child, mut rpc) =
                        concord::ConcordRpc::spawn(&self.binary, &self.dir, false).await?;
                    rpc.call("core.init", json!({"home":dir})).await?;
                    let result = Self::validate(&mut rpc, check_path).await;
                    drop(rpc);
                    let _ = child.kill().await;
                    result
                };
                check_res.map_err(|err| {
                    let msg = err.to_string();
                    if msg.starts_with("内核检查失败") {
                        err
                    } else if let Some(reason) = diagnostic::diagnostic(&msg) {
                        anyhow::anyhow!("内核检查失败，{reason}")
                    } else {
                        err
                    }
                })
            })
            .await
            .context("内核检查超时，请确认规则文件与网络可用")?;
            result?;
            return Ok(text);
        }
        let mut command = self.command();
        command.args(["-t", "-f"]).arg(dunce::simplified(&path));
        timeout(Duration::from_secs(30), diagnostic::check(command))
            .await
            .context("内核检查超时，请确认规则文件与网络可用")??;
        Ok(text)
    }

    async fn validate(rpc: &mut concord::ConcordRpc, check_path: &Path) -> Result<()> {
        let res = rpc
            .call(
                "config.validate",
                json!({ "profile": { "path": check_path } }),
            )
            .await?;
        if let Some(first) = res
            .get("issues")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
        {
            let msg = first
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(reason) = diagnostic::diagnostic(msg) {
                bail!("内核检查失败，{reason}");
            }
            bail!("内核检查失败，请检查运行配置和内核版本");
        }
        Ok(())
    }

    fn apply_params(&self, rpc: &concord::ConcordRpc) -> Result<Value> {
        let text = fs::read_to_string(self.config()).context("无法读取运行配置")?;
        let mut cfg = crate::config::parse(&text)?;
        let mut selection = json!({});
        if cfg["profile"]["store-selected"] != false
            && let Some(path) = &self.selections
            && path.try_exists()?
        {
            let mut saved: std::collections::BTreeMap<String, String> =
                serde_json::from_slice(&fs::read(path)?)?;
            saved.retain(|name, node| {
                name == "GLOBAL"
                    || crate::config::array(&cfg, "proxy-groups").iter().any(|g| {
                        g["name"] == *name
                            && (g["include-all"] == true
                                || g["include-all-proxies"] == true
                                || g["include-all-providers"] == true
                                || !crate::config::array(g, "use").is_empty()
                                || crate::config::array(g, "proxies")
                                    .iter()
                                    .any(|p| p == node.as_str()))
                    })
            });
            selection = json!(saved);
        }
        // The host has already staged the complete working config. Passing the same
        // file as a profile plus overlay makes Concord rewrite it with its defaults.
        if rpc.supports("config.general") {
            return Ok(json!({"selection":selection}));
        }
        if let Some(map) = cfg.as_object_mut() {
            for key in [
                "proxies",
                "proxy-groups",
                "sub-rules",
                "rules",
                "external-controller",
                "secret",
            ] {
                map.shift_remove(key);
            }
        }
        Ok(
            json!({"profile":{"path":dunce::simplified(&self.config())},"overlay":cfg,"selection":selection}),
        )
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
    rpc: Option<concord::ConcordRpc>,
    #[cfg(target_os = "macos")]
    output: Option<CoreOutput>,
    pub api: Api,
    pub files: CoreFiles,
    pub version: String,
    pub(super) standby: bool,
    pub(super) mixed_ready: bool,
    pub(super) faults: Vec<Value>,
    pub(super) warnings: String,
    #[cfg(unix)]
    _socket_dir: Option<tempfile::TempDir>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MixedPort {
    Optional,
    Required,
    /// Only an explicit request to enable the system proxy retries a failed bind.
    RetryOnce,
}

impl Process {
    pub(super) fn patch_for(&self, next: &Value) -> Option<Value> {
        let rpc = self.rpc.as_ref()?;
        if !rpc.supports("config.patch") || !rpc.supports("config.general") {
            return None;
        }
        let previous = crate::config::parse(&fs::read_to_string(self.files.config()).ok()?).ok()?;
        general_patch(previous, next)
    }

    pub(super) async fn patch_verified(
        &mut self,
        patch: Value,
        cfg: &Value,
        mixed: MixedPort,
    ) -> Result<()> {
        let rpc = self.rpc.as_mut().context("内核不支持增量配置")?;
        rpc.call("config.patch", patch.clone()).await?;
        let actual = rpc.call("config.general", json!({})).await?;
        for (key, value) in patch.as_object().unwrap() {
            ensure!(actual[key] == *value, "内核未应用 {key}");
        }
        self.verify(cfg, mixed).await
    }

    pub(super) async fn save_selections(&mut self) -> Result<()> {
        if let Some(path) = &self.files.selections
            && let Some(rpc) = &mut self.rpc
            && rpc.supports("config.general")
        {
            let general = rpc.call("config.general", json!({})).await?;
            let selected = &general["selections"];
            ensure!(selected.is_object(), "无法读取内核选点");
            let data = serde_json::to_vec(selected)?;
            if fs::read(path).ok().as_ref() != Some(&data) {
                atomic_write(path, &data)?;
            }
        }
        Ok(())
    }

    pub async fn reload(&mut self) -> Result<()> {
        self.save_selections().await?;
        self.apply_files().await
    }

    async fn apply_files(&mut self) -> Result<()> {
        if let Some(rpc) = &mut self.rpc {
            let result = rpc
                .call("config.apply", self.files.apply_params(rpc)?)
                .await?;
            self.warnings = super::diagnostics::warnings(&result);
        } else {
            self.api.reload(&self.files.config()).await?;
        }
        Ok(())
    }

    pub(super) async fn reload_verified(&mut self, cfg: &Value, mixed: MixedPort) -> Result<()> {
        self.apply_files().await?;
        self.verify(cfg, mixed).await
    }

    pub(super) fn faulty(&self, service: &str) -> bool {
        self.faults.iter().any(|f| f["service"] == service)
    }

    async fn refresh_faults(&mut self) -> Result<()> {
        if let Some(rpc) = &mut self.rpc
            && rpc.supports("engine.state")
        {
            let state = rpc.subscribe("engine.state", json!({})).await?.snapshot;
            ensure!(state["state"] == "running", "内核尚未运行");
            let faults = crate::config::array(&state, "faults");
            #[cfg(target_os = "macos")]
            if let Some(log) = &self.output {
                for fault in faults.iter().filter(|f| !self.faults.contains(f)) {
                    log.write(
                        "listener",
                        &format!(
                            "{} {}",
                            crate::config::string(fault, "service"),
                            crate::config::string(fault, "reason")
                        ),
                    )
                    .await;
                }
            }
            self.faults = faults.to_vec();
        }
        Ok(())
    }

    pub(super) async fn verify(&mut self, cfg: &Value, mixed: MixedPort) -> Result<()> {
        self.mixed_ready = false;
        let port = u16::try_from(cfg["mixed-port"].as_u64().unwrap_or(0))?;
        self.refresh_faults().await?;
        if mixed == MixedPort::RetryOnce
            && port != 0
            && self.faulty("mixed")
            && let Some(rpc) = &mut self.rpc
        {
            rpc.call("config.patch", json!({"mixedPort":port})).await?;
            self.refresh_faults().await?;
        }
        let mut current: Value = self.api.get("/configs").await?;
        // Mihomo reports zero on a failed bind. Retry only this listener, keeping
        // the current groups, routes and other working listeners intact.
        if mixed == MixedPort::RetryOnce && port != 0 && current["mixed-port"] == 0 {
            self.api.patch(json!({"mixed-port": port})).await?;
            current = self.api.get("/configs").await?;
        }
        if cfg["tun"]["enable"] == true && (self.faulty("tun") || current["tun"]["enable"] != true)
        {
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
        // A TCP connection alone could reach another client. Check our private
        // controller first, even when the previous snapshot reported success.
        let bound = port != 0 && !self.faulty("mixed") && current["mixed-port"] == port;
        let loopback = !current["allow-lan"]
            .as_bool()
            .unwrap_or(cfg["allow-lan"] == true)
            || matches!(
                current["bind-address"]
                    .as_str()
                    .or_else(|| cfg["bind-address"].as_str()),
                None | Some("*" | "127.0.0.1" | "0.0.0.0")
            );
        if mixed != MixedPort::Optional {
            ensure!(
                bound,
                "内核未能监听混合端口 {port}。请释放该端口后重试，或在「内核设置」中更换端口。"
            );
            ensure!(
                loopback,
                "混合端口 {port} 未绑定到本机回环地址，请检查绑定地址或关闭「允许局域网连接」。"
            );
            timeout(
                Duration::from_secs(2),
                tokio::net::TcpStream::connect(("127.0.0.1", port)),
            )
            .await
            .with_context(|| format!("连接本机混合端口 {port} 超时"))?
            .with_context(|| format!("本机混合端口 {port} 不可用"))?;
        }
        self.mixed_ready = bound && loopback;
        Ok(())
    }

    pub(super) async fn start_verified(
        files: CoreFiles,
        cfg: &Value,
        standby: bool,
        mixed: MixedPort,
        #[cfg(target_os = "macos")] output: CoreOutput,
    ) -> Result<Self> {
        let mut process = Self::spawn(
            files,
            #[cfg(target_os = "macos")]
            Some(output),
        )
        .await?;
        process.standby = standby;
        if let Err(error) = process.verify(cfg, mixed).await {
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
        let mut dir = None;
        #[cfg(target_os = "macos")]
        let capture_output = output.is_some();
        #[cfg(not(target_os = "macos"))]
        let capture_output = false;

        let mut warnings = String::new();
        let (child, rpc, api) = if files.is_concord {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let addr = listener.local_addr()?;
            drop(listener);
            let secret = uuid::Uuid::new_v4().simple().to_string();
            #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
            let (mut child, rpc) =
                concord::ConcordRpc::spawn(&files.binary, &files.dir, capture_output).await?;
            #[cfg(target_os = "macos")]
            if let Some(log) = &output {
                log.capture(child.stdout.take().unwrap(), "stdout");
                log.capture(child.stderr.take().unwrap(), "stderr");
            }
            rpc.call(
                "core.init",
                json!({ "home": dunce::simplified(&files.dir) }),
            )
            .await?;
            let mut params = files.apply_params(&rpc)?;
            params["host"] = json!({"externalController":addr.to_string(),"secret":secret});
            warnings = super::diagnostics::warnings(&rpc.call("config.apply", params).await?);
            rpc.call("engine.start", json!({})).await?;
            let mut api = Api::tcp(addr, secret);
            api.rpc = Some(rpc.client.clone());
            (child, Some(rpc), api)
        } else {
            #[cfg(unix)]
            let path = {
                use std::os::unix::fs::PermissionsExt;

                let tmp = tempfile::Builder::new()
                    .prefix("party-")
                    .permissions(fs::Permissions::from_mode(0o700))
                    .tempdir_in("/tmp")?;
                let path = tmp.path().join("api.sock");
                dir = Some(tmp);
                path
            };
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
            #[allow(unused_mut)]
            let mut child = cmd.spawn().context("无法启动内核")?;
            #[cfg(target_os = "macos")]
            if let Some(log) = &output {
                log.capture(child.stdout.take().unwrap(), "stdout");
                log.capture(child.stderr.take().unwrap(), "stderr");
            }
            (child, None, Api::new(path))
        };
        let mut core = Self {
            child,
            rpc,
            #[cfg(target_os = "macos")]
            output,
            api,
            files,
            version: String::new(),
            standby: false,
            mixed_ready: false,
            faults: Vec::new(),
            warnings,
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
        if self.rpc.take().is_some()
            && timeout(Duration::from_secs(3), self.child.wait())
                .await
                .is_ok()
        {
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

fn general_patch(mut previous: Value, next: &Value) -> Option<Value> {
    let mut patch = json!({});
    for (key, field) in [
        ("mode", "mode"),
        ("log-level", "logLevel"),
        ("ipv6", "ipv6"),
        ("tcp-concurrent", "tcpConcurrent"),
        ("unified-delay", "unifiedDelay"),
    ] {
        if previous[key] != next[key] && !next[key].is_null() {
            patch[field] = next[key].clone();
            previous[key] = next[key].clone();
        }
    }
    (previous == *next && patch != json!({})).then_some(patch)
}

#[cfg(test)]
mod patch_tests {
    use super::*;
    #[test]
    fn patch_requires_only_general_changes() {
        let old = json!({"mode":"rule","rules":["MATCH,A"]});
        let mut next = old.clone();
        assert!(general_patch(old.clone(), &next).is_none());
        next["mode"] = json!("global");
        next["tcp-concurrent"] = json!(true);
        assert_eq!(
            general_patch(old.clone(), &next),
            Some(json!({"mode":"global","tcpConcurrent":true}))
        );
        next["rules"] = json!(["MATCH,B"]);
        assert!(general_patch(old, &next).is_none());
    }
}
